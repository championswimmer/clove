//! Terminal UI for clove: browse clones across repos, create, remove, mount,
//! refresh the golden image with live progress, and cd into a clone on exit.
//!
//! The UI draws on stderr, so `cd "$(clove)"` works even without the shell
//! integration: the chosen path is printed on stdout after the screen closes.

mod add_repo;
mod app;
mod diffview;
mod fmt;
mod jobs;
mod keys;
mod layout;
mod lineage;
mod list;
mod modals;
mod model;
mod panes;
mod splash;
mod split;
mod theme;
mod tooltip;
mod ui;
mod worker;

#[cfg(test)]
mod tests;

use anyhow::Result;
use app::{App, Effect, Exit};
use model::Msg;
use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;
use ratatui::crossterm::event::{
    self, DisableBracketedPaste, DisableFocusChange, DisableMouseCapture, EnableBracketedPaste,
    EnableFocusChange, EnableMouseCapture,
};
use ratatui::crossterm::execute;
use ratatui::crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
};
use std::io::{IsTerminal, Stderr};
use std::path::Path;
use std::sync::mpsc;
use std::sync::{Once, OnceLock};
use std::thread::ThreadId;
use std::time::{Duration, Instant};

pub fn run(start_dir: &Path) -> Result<()> {
    if !std::io::stderr().is_terminal() {
        anyhow::bail!("clove's terminal UI needs a terminal");
    }
    // Last known clone statuses at once; git is asked in the background.
    clove_core::memo::serve_saved(true);
    let (repos, idx, notice) = worker::discover(start_dir);
    let mut app = App::new(repos, idx);
    app.start_dir = start_dir.to_path_buf();
    app.integrated = std::env::var_os("CLOVE_CD_FILE").is_some();
    app.notice = notice;
    app.now_unix = clove_core::util::now_unix();

    let (tx, rx) = mpsc::channel::<Msg>();
    // Before the screen is taken over: diff tints follow the terminal's background.
    theme::detect_background();
    let mut term = Term::enter()?;
    let start = Instant::now();
    let mut splash = splash::Splash::new();
    let mut effects = vec![];
    if app.repos.is_empty() {
        // First run: nothing to show but the way to add a repo.
        effects.extend(app.open_add_repo());
    }
    let mut pointer_shown = model::Pointer::Default;
    app.panes = panes::Panes::load(&panes::Panes::path());
    // Without it (no inotify watches left, say) the TUI polls faster instead.
    let watcher = {
        let tx = tx.clone();
        clove_core::watch::Watcher::new(move |_| {
            let _ = tx.send(Msg::FsChanged);
        })
        .ok()
    };
    app.poll.watching = watcher.is_some();
    worker::check_agents(tx.clone());

    while app.exit.is_none() {
        app.now_ms = start.elapsed().as_millis() as u64;
        app.now_unix = clove_core::util::now_unix();
        if app.needs_reload() {
            effects.push(Effect::Load);
        }
        if app.needs_pr_check() {
            effects.push(Effect::CheckPrs { force: false });
        }
        if app.needs_procs()
            && let Some(root) = app.root()
        {
            effects.push(Effect::LoadProcs { root });
        }
        if app.needs_refresh_poll()
            && let Some(root) = app.root()
        {
            effects.push(Effect::LoadRefresh { root });
        }
        if app.needs_usage()
            && let Some(root) = app.root()
        {
            effects.push(Effect::LoadUsage { root });
        }
        if app.needs_schedule()
            && let Some(root) = app.root()
        {
            effects.push(Effect::LoadSchedule { root });
        }
        if app.needs_sessions()
            && let Some(root) = app.root()
        {
            effects.push(Effect::LoadSessions { root });
        }
        if app.needs_suggestions()
            && let Some(root) = app.root()
        {
            effects.push(Effect::LoadSuggestions { root });
        }
        if app.needs_upgrade_check() && std::env::var_os("CLOVE_NO_UPDATE_CHECK").is_none() {
            effects.push(Effect::CheckUpgrade { force: false });
        }
        for e in effects.drain(..) {
            perform(e, &mut app, &tx, &mut term);
        }
        let mut tick = app.tick_ms();
        term.terminal.draw(|f| {
            if let Some(next) = splash.draw(f, app.now_ms) {
                tick = next;
            } else {
                ui::draw(f, &mut app);
            }
        })?;
        if app.drawn.pointer != pointer_shown {
            set_pointer(app.drawn.pointer);
            pointer_shown = app.drawn.pointer;
        }

        let timeout = Duration::from_millis(tick);
        if event::poll(timeout)? {
            app.now_ms = start.elapsed().as_millis() as u64;
            loop {
                let ev = event::read()?;
                if matches!(ev, event::Event::Resize(..)) {
                    app.settle();
                }
                if !splash.consume(&ev) {
                    effects.extend(app.on_input(ev));
                }
                if app.exit.is_some() || !event::poll(Duration::ZERO)? {
                    break;
                }
            }
        }
        // Fresh clock: a job that ends while polling would otherwise end at the
        // time it was drawn, e.g. a spare-clone `new` reading 0ms.
        app.now_ms = start.elapsed().as_millis() as u64;
        while let Ok(msg) = rx.try_recv() {
            effects.extend(app.on_msg(msg));
        }
        if let (Some(w), Some(t)) = (&watcher, app.poll.watch.take()) {
            w.sync(t);
        }
    }
    drop(term);

    if let Some(Exit::On(name)) = &app.exit {
        let m = clove_core::machines::get(name)?;
        let status = m.ssh(&["tui".into()], true).status();
        if let Err(e) = status {
            eprintln!("clove: run ssh: {e}");
        }
        return run(start_dir);
    }
    if let Some(Exit::CdThen(path, args)) = &app.exit
        && let Some(f) = std::env::var_os("CLOVE_CD_FILE")
    {
        let mut then = std::path::PathBuf::from(&f).into_os_string();
        then.push(".then");
        std::fs::write(&f, path.as_os_str().as_encoded_bytes())?;
        std::fs::write(then, args.join(" "))?;
        return Ok(());
    }
    if let Some(Exit::Cd(path)) = app.exit {
        let wrote = std::env::var_os("CLOVE_CD_FILE")
            .is_some_and(|f| std::fs::write(f, path.as_os_str().as_encoded_bytes()).is_ok());
        if !wrote {
            if std::io::stdout().is_terminal() {
                // Nobody captures stdout, so the path would just be printed: a
                // program can't change its parent shell's directory by itself.
                eprintln!(
                    "clove can't cd your shell without its shell integration.\n  \
                     once: clove shell-init --install   (then open a new terminal)\n  \
                     now:  cd {}",
                    shell_quote(&path.to_string_lossy())
                );
            } else {
                // `cd "$(clove)"`
                println!("{}", path.display());
            }
        }
    }
    Ok(())
}

fn shell_quote(s: &str) -> String {
    if s.chars()
        .all(|c| c.is_ascii_alphanumeric() || "/._-~+".contains(c))
    {
        s.to_string()
    } else {
        format!("'{}'", s.replace('\'', r"'\''"))
    }
}

fn perform(e: Effect, app: &mut App, tx: &mpsc::Sender<Msg>, term: &mut Term) {
    match e {
        Effect::Load => {
            if app.poll.loading {
                app.poll.reload_queued = true;
            } else if let Some(root) = app.root() {
                app.poll.loading = true;
                worker::load(tx.clone(), root);
            }
        }
        Effect::CheckPrs { force } => {
            if let Some(root) = app.root() {
                app.poll.prs_checked.insert(root.clone(), app.now_ms);
                worker::check_prs(tx.clone(), root, force);
            }
        }
        Effect::LoadRefs => {
            if let Some(root) = app.root() {
                worker::load_refs(tx.clone(), root);
            }
        }
        Effect::Spawn { id, root } => {
            if let Some(job) = app.jobs.iter().find(|j| j.id == id) {
                worker::run_task(tx.clone(), id, root, job.task.clone());
            }
        }
        Effect::OpenEditor(path) => match open_editor(term, &path) {
            Ok(what) => app.toast(model::ToastKind::Ok, format!("opened in {what}")),
            Err(e) => app.toast(model::ToastKind::Err, format!("{e:#}")),
        },
        Effect::Resolve { root, name } => {
            let ran = clove_core::Clove::open(&root).and_then(|c| {
                let (who, mut cmd) = c.resolver_command(&name)?;
                term.suspend();
                eprintln!("→ starting {who} in {name}; the TUI comes back when it exits");
                let status = cmd.status();
                term.resume()?;
                status?;
                Ok((who, c.info(&name, false)?.operation))
            });
            match ran {
                Ok((_, None)) => app.toast(model::ToastKind::Ok, format!("{name}: update finished")),
                Ok((who, Some(_))) => app.toast(
                    model::ToastKind::Warn,
                    format!("{name} is still stopped on conflicts after {who}; R again, or U continues once fixed, X aborts"),
                ),
                Err(e) => app.toast(model::ToastKind::Err, format!("{e:#}")),
            }
            app.poll.loaded_ms = None;
        }
        Effect::LoadDiff { root, name } => diffview::load_diff(tx.clone(), root, name),
        Effect::LoadCheckpoints { root, name } => modals::rewind::load_checkpoints(tx.clone(), root, name),
        Effect::LoadRefresh { root } => {
            if !app.poll.refresh_loading {
                app.poll.refresh_loading = true;
                app.poll.refresh_ms = Some(app.now_ms);
                modals::background::load(tx.clone(), root);
            }
        }
        Effect::LoadProcs { root } => {
            if !app.poll.procs_loading {
                app.poll.procs_loading = true;
                app.poll.procs_ms = Some(app.now_ms);
                modals::procs::load_procs(tx.clone(), root);
            }
        }
        Effect::LoadUsage { root } => {
            if app.usage_asked() {
                modals::usage::load_usage(tx.clone(), root);
            }
        }
        Effect::LoadSchedule { root } => {
            if app.schedule_asked() {
                modals::schedule::load(tx.clone(), root);
            }
        }
        Effect::LoadUsageInside { root, what } => modals::usage::load_inside(tx.clone(), root, what),
        Effect::LoadSessions { root } => {
            if !app.poll.sessions_loading {
                app.poll.sessions_loading = true;
                app.poll.sessions_ms = Some(app.now_ms);
                modals::sessions::load_sessions(tx.clone(), root);
            }
        }
        Effect::LoadSuggestions { root } => {
            if !app.poll.suggest_loading {
                app.poll.suggest_loading = true;
                app.poll.suggest_ms = Some(app.now_ms);
                modals::suggest::load_suggestions(tx.clone(), root);
            }
        }
        Effect::Resume { id } => {
            match resume(term, &id) {
                Ok(what) => app.toast(model::ToastKind::Ok, what),
                Err(e) => app.toast(model::ToastKind::Err, format!("{e:#}")),
            }
            app.poll.sessions_ms = None;
            app.poll.procs_ms = None;
        }
        Effect::CheckUpgrade { force } => {
            app.poll.upgrade_checked_ms = Some(app.now_ms);
            worker::check_upgrade(tx.clone(), force);
        }
        Effect::FindRepos => add_repo::find(tx.clone()),
        Effect::LoadFeedbackDetails => modals::feedback::load(tx.clone()),
        Effect::PreviewInit(path) => add_repo::preview(tx.clone(), path),
        Effect::SetLiveIn {
            root,
            name,
            value,
            then,
        } => {
            let layer = clove_core::settings::Layer::You;
            let w = modals::settings::ConfigWrite {
                path: layer.path(&root, &name),
                root,
                layer,
                key: "clone_root",
                value: value.clone(),
            };
            if let Err(e) = modals::settings::write_config(&w) {
                app.on_live_in_refused(then.clone(), value, format!("{e:#}"));
            }
            add_repo::preview(tx.clone(), then);
        }
        Effect::AddFstab { root, then } => {
            match add_fstab(term, &root) {
                Ok(msg) => app.toast(model::ToastKind::Ok, msg),
                Err(e) => app.toast(model::ToastKind::Err, format!("{e:#}")),
            }
            add_repo::preview(tx.clone(), then);
        }
        Effect::MoveLiveIn { root } => match add_fstab(term, &root) {
            Ok(_) => {
                for e in app.spawn(model::Task::MoveLiveIn, model::After::Nothing) {
                    perform(e, app, tx, term);
                }
            }
            Err(e) => app.toast(model::ToastKind::Err, format!("{e:#}")),
        },
        Effect::SetConfig(w) => match modals::settings::write_config(&w) {
            Ok((msg, note)) => {
                app.toast(model::ToastKind::Ok, msg);
                if let Some(n) = note {
                    app.toast(model::ToastKind::Warn, n);
                }
            }
            Err(e) => app.toast(model::ToastKind::Err, format!("{e:#}")),
        },
        Effect::SaveLayout => {
            if let Err(e) = app.panes.save(&panes::Panes::path()) {
                app.toast(model::ToastKind::Err, format!("saving panel sizes: {e}"));
            }
        }
        Effect::SetGroup { root, clones, group } => {
            let res = clove_core::Clove::open(&root).and_then(|c| c.set_group(&clones, group.as_deref()));
            match res {
                Ok(names) => {
                    let who = match names.as_slice() {
                        [one] => one.clone(),
                        many => format!("{} clones", many.len()),
                    };
                    let msg = match &group {
                        Some(g) => format!("{who} → {g}"),
                        None => format!("{who} ungrouped"),
                    };
                    app.toast(model::ToastKind::Ok, msg);
                    app.poll.loaded_ms = None;
                }
                Err(e) => app.toast(model::ToastKind::Err, format!("{e:#}")),
            }
        }
        Effect::CancelRefresh { root } => {
            match clove_core::Clove::open(&root).and_then(|c| c.cancel_refresh()) {
                Ok(Some(p)) => app.toast(
                    model::ToastKind::Info,
                    format!("cancelling: {}; the current image stays", p.describe()),
                ),
                Ok(None) => app.toast(model::ToastKind::Info, "no refresh running"),
                Err(e) => app.toast(model::ToastKind::Err, format!("{e:#}")),
            }
            app.poll.loaded_ms = None;
        }
        Effect::SaveRepoOrder(roots) => {
            if let Err(e) = clove_core::repo_order::set(&roots) {
                app.toast(model::ToastKind::Err, format!("saving the repo order: {e:#}"));
            }
        }
        Effect::EditConfig(path) => {
            let res = clove_core::config::ensure_file(&path).and_then(|_| open_editor(term, &path));
            match res {
                // The editor may have changed anything: reload everything.
                Ok(_) => {
                    app.toast(model::ToastKind::Ok, format!("opened {}", fmt::tilde(&path)));
                    app.poll.loaded_ms = None;
                }
                Err(e) => app.toast(model::ToastKind::Err, format!("{e:#}")),
            }
        }
    }
}

/// Linux: adds the repo's /etc/fstab line with sudo, the screen handed to
/// sudo's password prompt meanwhile. Nothing to do when it has one.
fn add_fstab(term: &mut Term, root: &Path) -> Result<String> {
    let c = clove_core::Clove::discover(root)?;
    let Some(plan) = c.fstab_plan() else {
        return Ok("/etc/fstab already has the line".into());
    };
    term.suspend();
    eprintln!(
        "clove needs your password to add a line to /etc/fstab so clones live in {}:\n  {}",
        plan.folder.display(),
        plan.line
    );
    let added = c.add_fstab_line(clove_core::fstab::Elevation::Sudo);
    term.resume()?;
    added?;
    Ok(format!(
        "added to /etc/fstab: clones live in {}",
        fmt::tilde(&plan.folder)
    ))
}

/// Rejoins an agent session: the screen goes to the agent, in the folder
/// the session ran in, until it exits. Refused while the session runs.
fn resume(term: &mut Term, id: &str) -> Result<String> {
    use clove_core::sessions;
    let (idx, s, f) = sessions::lookup(id)?;
    let plan = sessions::resume_plan(&idx, &s, &f)?;
    if let Some(lv) = sessions::running(&s.source, &plan) {
        anyhow::bail!("it still runs (pid {}): switch to its terminal", lv.pid);
    }
    plan.ready()?;
    let mut cmd = plan.command();
    // The UI draws on stderr; stdout may be a pipe (`cd "$(clove)"`).
    if let Ok(tty) = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open("/dev/tty")
    {
        cmd.stdin(tty.try_clone()?).stdout(tty.try_clone()?).stderr(tty);
    }
    term.suspend();
    eprintln!("→ {}\n  clove comes back when it exits", plan.shell());
    let status = cmd.status();
    term.resume()?;
    let status = status.map_err(|e| anyhow::anyhow!("run {}: {e}", plan.program))?;
    Ok(format!("{} exited ({status})", s.source_label))
}

/// Runs `$VISUAL`/`$EDITOR` on the path with the screen handed back to it.
fn open_editor(term: &mut Term, path: &Path) -> Result<String> {
    let editor = ["VISUAL", "EDITOR"]
        .iter()
        .filter_map(|v| std::env::var(v).ok())
        .find(|v| !v.trim().is_empty());
    let (shown, mut cmd) = match editor {
        Some(ed) => {
            let mut c = clove_core::util::command("sh");
            // $EDITOR may carry flags ("code -w"), so let the shell split it.
            c.arg("-c").arg(format!("{ed} \"$1\"")).arg("sh").arg(path);
            (ed.split_whitespace().next().unwrap_or("editor").to_string(), c)
        }
        None if cfg!(target_os = "macos") => {
            let mut c = clove_core::util::command("open");
            // A file opens in the default text editor; a folder in Finder.
            if path.is_file() {
                c.arg("-t");
            }
            c.arg(path);
            let what = if path.is_file() {
                "your text editor"
            } else {
                "Finder"
            };
            (what.to_string(), c)
        }
        None => anyhow::bail!("set $EDITOR to open clones"),
    };
    term.suspend();
    let dir = if path.is_dir() {
        path
    } else {
        path.parent().unwrap_or(path)
    };
    let status = cmd.current_dir(dir).status();
    term.resume()?;
    let status = status?;
    if !status.success() {
        anyhow::bail!("{shown} exited with {status}");
    }
    Ok(shown)
}

static MAIN_THREAD: OnceLock<ThreadId> = OnceLock::new();
static HOOK: Once = Once::new();

struct Term {
    terminal: Terminal<CrosstermBackend<Stderr>>,
    active: bool,
}

impl Term {
    fn enter() -> Result<Self> {
        MAIN_THREAD.get_or_init(|| std::thread::current().id());
        HOOK.call_once(|| {
            let prev = std::panic::take_hook();
            std::panic::set_hook(Box::new(move |info| {
                // Worker panics become error toasts; printing them would tear the screen.
                if MAIN_THREAD.get() != Some(&std::thread::current().id()) {
                    return;
                }
                restore();
                prev(info);
            }));
        });
        setup()?;
        let mut terminal = Terminal::new(CrosstermBackend::new(std::io::stderr()))?;
        full_clear(&mut terminal)?;
        Ok(Self {
            terminal,
            active: true,
        })
    }

    fn suspend(&mut self) {
        if self.active {
            restore();
            self.active = false;
        }
    }

    fn resume(&mut self) -> Result<()> {
        setup()?;
        self.active = true;
        full_clear(&mut self.terminal)?;
        Ok(())
    }
}

impl Drop for Term {
    fn drop(&mut self) {
        if self.active {
            restore();
        }
    }
}

/// Clears the screen and forgets the last frame so the next draw is complete.
/// `Terminal::clear` would query the cursor position, which some terminals
/// (and multiplexers over slow links) never answer.
fn full_clear(t: &mut Terminal<CrosstermBackend<Stderr>>) -> Result<()> {
    let size = t.size()?;
    t.resize(ratatui::layout::Rect::new(0, 0, size.width, size.height))?;
    Ok(())
}

fn setup() -> Result<()> {
    enable_raw_mode()?;
    execute!(
        std::io::stderr(),
        EnterAlternateScreen,
        EnableMouseCapture,
        EnableBracketedPaste,
        // Focus events pause the process scans while another window is in front.
        EnableFocusChange
    )?;
    Ok(())
}

/// OSC 22: a hand over clickable things, a resize arrow over dividers, in
/// terminals that support pointer shapes (ghostty, kitty, WezTerm, foot);
/// others ignore it.
fn set_pointer(shape: model::Pointer) {
    use std::io::Write;
    let mut e = std::io::stderr();
    let _ = write!(e, "\x1b]22;{}\x1b\\", shape.name());
    let _ = e.flush();
}

fn restore() {
    set_pointer(model::Pointer::Default);
    let _ = execute!(
        std::io::stderr(),
        DisableBracketedPaste,
        DisableFocusChange,
        DisableMouseCapture,
        LeaveAlternateScreen,
        ratatui::crossterm::cursor::Show
    );
    let _ = disable_raw_mode();
}
