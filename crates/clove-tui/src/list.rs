//! The main view: the clone list's keys, what they do to the selected row,
//! and the footer hints that advertise them.

use crate::app::{App, Effect, Exit};
use crate::keys::{Binding, Hint, Key, bind, hint};
use crate::lineage::{self, Folds};
use crate::modals::log::RemovalsView;
use crate::model::*;
use crate::panes::{self, SplitId};
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

impl App {
    pub(crate) fn on_filter_key(&mut self, k: KeyEvent) -> Vec<Effect> {
        match crate::keys::find(FILTER, k) {
            Some(Filter::Clear) => {
                self.list.filtering = false;
                self.list.filter.clear();
                self.list.selected = 0;
            }
            Some(Filter::Keep) => self.list.filtering = false,
            Some(Filter::Back) => {
                if self.list.filter.pop().is_none() {
                    self.list.filtering = false;
                }
                self.list.selected = 0;
            }
            Some(Filter::Move) => return self.on_main_key(k),
            Some(Filter::Erase) => {
                self.list.filter.clear();
                self.list.selected = 0;
            }
            None => {
                if let KeyCode::Char(c) = k.code
                    && !k.modifiers.contains(KeyModifiers::CONTROL)
                {
                    self.list.filter.push(c);
                    self.list.selected = 0;
                }
            }
        }
        vec![]
    }

    pub(crate) fn move_sel(&mut self, delta: isize) {
        let n = self.rows();
        if n == 0 {
            self.list.selected = 0;
            return;
        }
        let i = self.list.selected as isize + delta;
        self.list.selected = i.clamp(0, n as isize - 1) as usize;
    }

    pub fn switch_repo(&mut self, idx: usize) -> Vec<Effect> {
        if idx >= self.repos.len() || idx == self.repo_idx {
            return vec![];
        }
        self.repo_idx = idx;
        self.list.selected = 0;
        self.list.marks.clear();
        self.list.filter.clear();
        self.list.filtering = false;
        self.list.scroll = Smooth::default();
        self.list.wt_scroll = Smooth::default();
        self.poll.loaded_ms = None;
        if self.poll.loading {
            // The in-flight load is for the old repo; let the next tick reload.
            return vec![];
        }
        vec![Effect::Load]
    }

    /// Swaps the current repo with its neighbour; the order is saved for
    /// every surface.
    fn move_repo(&mut self, d: isize) -> Vec<Effect> {
        let Some(to) = self
            .repo_idx
            .checked_add_signed(d)
            .filter(|&i| i < self.repos.len())
        else {
            return vec![];
        };
        self.repos.swap(self.repo_idx, to);
        self.repo_idx = to;
        vec![Effect::SaveRepoOrder(
            self.repos.iter().map(|r| r.root.clone()).collect(),
        )]
    }

    pub(crate) fn on_main_key(&mut self, k: KeyEvent) -> Vec<Effect> {
        let Some(action) = crate::keys::find(MAIN, k) else {
            return vec![];
        };
        let page = self.drawn.list_height.max(1) as isize;
        match action {
            Main::Back if !self.list.marks.is_empty() => self.list.marks.clear(),
            Main::Back | Main::Quit => {
                if !self.list.filter.is_empty() {
                    self.list.filter.clear();
                    self.list.selected = 0;
                } else {
                    self.request_quit();
                }
            }
            Main::Move(d) => self.move_sel(d),
            Main::Page(d) => self.move_sel(d * page),
            Main::Top => self.list.selected = 0,
            Main::Bottom => self.move_sel(isize::MAX / 2),
            Main::NextRepo if !self.repos.is_empty() => {
                return self.switch_repo((self.repo_idx + 1) % self.repos.len());
            }
            Main::PrevRepo if !self.repos.is_empty() => {
                let n = self.repos.len();
                return self.switch_repo((self.repo_idx + n - 1) % n);
            }
            Main::NextRepo | Main::PrevRepo => {}
            Main::MoveRepo(d) => return self.move_repo(d),
            Main::JumpRepo => {
                if let KeyCode::Char(c @ '1'..='9') = k.code {
                    return self.switch_repo(c as usize - '1' as usize);
                }
            }
            Main::Reload => {
                // A manual reload asks git again instead of trusting the memo.
                clove_core::memo::clear();
                self.poll.procs_ms = None;
                self.poll.sessions_ms = None;
                return vec![Effect::Load, Effect::CheckPrs { force: true }];
            }
            Main::New => return self.open_new(),
            Main::Remove => self.open_remove(),
            Main::Mark => self.toggle_mark(),
            Main::Mount => return self.mount_selected(After::Nothing),
            Main::Unmount => return self.unmount_selected(),
            Main::Update => return self.update_selected(false),
            Main::Abort => return self.update_selected(true),
            Main::Resolve => return self.resolve_selected(),
            Main::Refresh => return self.refresh(),
            Main::CancelRefresh => return self.cancel_refresh(),
            Main::Init => return self.init(),
            Main::Deinit => return self.open_deinit(),
            Main::AddRepo => return self.open_add_repo(),
            Main::Cd => return self.cd_selected(),
            Main::Open => return self.open_selected(),
            Main::OpenRepo => return self.root().map(Effect::OpenEditor).into_iter().collect(),
            Main::Checkpoint if self.selected_clone().is_some() => return self.checkpoint_selected(),
            Main::Checkpoint => self.open_adopt(),
            Main::Rewind => return self.open_rewind(),
            Main::Procs => return self.open_procs(),
            Main::Sessions => self.open_sessions(),
            Main::Fork => return self.open_fork(),
            Main::Fold(open) => self.fork_key(open),
            Main::FoldAll => self.toggle_all_forks(),
            Main::Rename => self.open_rename(),
            Main::Group => self.open_group(),
            Main::Close => self.open_close(),
            Main::Filter => self.list.filtering = true,
            Main::Help => self.modal = Some(Modal::Help),
            Main::Diff => return self.open_diff(),
            Main::Cleanup => return self.open_gc(),
            Main::Log => self.modal = Some(Modal::Removals(RemovalsView::default())),
            Main::Trash => self.open_trash(),
            Main::Undo => return self.undo(),
            Main::Timings => self.open_stats(),
            Main::Usage => return self.open_usage(),
            Main::Schedule => return self.open_schedule(),
            Main::Doctor => return self.open_doctor(),
            Main::Machines => self.open_machines(),
            Main::Suggest => self.open_suggest(),
            Main::Upgrade => return self.upgrade_key(),
            Main::Feedback => return self.open_feedback(),
            Main::Settings => self.open_settings(),
            Main::Resize | Main::ResetSizes => return self.resize_key(k.code),
            Main::Watch if self.background_build().is_some() => self.modal = Some(Modal::Background),
            Main::Watch => self.open_last_job(),
        }
        vec![]
    }

    /// `<` `>` move the detail panel's border, `{` `}` the sidebar's, `=`
    /// resets every panel. Applies to the layout last drawn.
    fn resize_key(&mut self, code: KeyCode) -> Vec<Effect> {
        let (id, pane, delta) = match code {
            KeyCode::Char('=') => {
                self.panes.reset_all();
                return vec![Effect::SaveLayout];
            }
            KeyCode::Char('{') => (SplitId::Body, panes::SIDEBAR, -2),
            KeyCode::Char('}') => (SplitId::Body, panes::SIDEBAR, 2),
            KeyCode::Char(c) => {
                let d = if c == '<' { -1 } else { 1 };
                if self.panes.body.shown(panes::DETAIL) {
                    (SplitId::Body, panes::DETAIL, 2 * d)
                } else {
                    (SplitId::Stack, panes::STACK_DETAIL, d)
                }
            }
            _ => return vec![],
        };
        if id == SplitId::Body && !self.panes.body.shown(pane) {
            return vec![];
        }
        if self.panes.get_mut(id).move_divider(pane, delta) {
            vec![Effect::SaveLayout]
        } else {
            vec![]
        }
    }

    /// ← folds the selected clone's forks, else goes to its parent; → unfolds
    /// them, else goes to its first fork.
    fn fork_key(&mut self, right: bool) {
        let rows = self.tree();
        let Some(row) = rows.get(self.list.selected) else {
            return;
        };
        let name = row.clone.name.clone();
        let (forks, open, parent) = (row.forks, row.open, row.parent.map(str::to_string));
        let next_is_kid = rows
            .get(self.list.selected + 1)
            .is_some_and(|r| r.parent == Some(name.as_str()));
        let Some(root) = self.root() else { return };
        let filtered = !self.list.filter.is_empty();
        match (right, forks > 0, open) {
            (false, true, true) if !filtered => self.folds.entry(root).or_default().set(&name, false),
            (false, _, _) => {
                if let Some(p) = parent {
                    self.select_clone(&p);
                }
            }
            (true, true, false) => self.folds.entry(root).or_default().set(&name, true),
            (true, true, true) if next_is_kid => self.list.selected += 1,
            _ => {}
        }
    }

    /// `*`: unfolds every lineage, or folds them all when all are open.
    fn toggle_all_forks(&mut self) {
        let Some(d) = self.current() else { return };
        let keep = self.selected_clone().map(|c| c.name.clone());
        let empty = Folds::default();
        let folds = self.folds.get(&d.root).unwrap_or(&empty);
        let f = lineage::Forest::new(&d.clones);
        let parents: Vec<String> = d
            .clones
            .iter()
            .filter(|c| !f.kids(&c.name).is_empty())
            .map(|c| c.name.clone())
            .collect();
        if parents.is_empty() {
            return;
        }
        let all_open = parents.iter().all(|p| !lineage::folded(&f, p, folds));
        let root = d.root.clone();
        let folds = self.folds.entry(root).or_default();
        for p in &parents {
            folds.set(p, !all_open);
        }
        if let Some(n) = keep {
            self.select_clone(&n);
        }
    }

    /// Selects clone `name`, or its nearest listed ancestor when folded away.
    fn select_clone(&mut self, name: &str) {
        let Some(d) = self.current() else { return };
        let f = lineage::Forest::new(&d.clones);
        let mut chain = vec![name.to_string()];
        let mut p = f.parent(name);
        while let Some(n) = p {
            if chain.iter().any(|c| c == n) {
                break;
            }
            chain.push(n.to_string());
            p = f.parent(n);
        }
        let vis: Vec<String> = self.visible().iter().map(|c| c.name.clone()).collect();
        if let Some(i) = chain.iter().find_map(|n| vis.iter().position(|v| v == n)) {
            self.list.selected = i;
        }
    }

    /// `c` on a clone: a checkpoint of it as it is now.
    fn checkpoint_selected(&mut self) -> Vec<Effect> {
        let Some(c) = self.selected_clone().cloned() else {
            return vec![];
        };
        if self.busy(&c.name).is_some() {
            return vec![];
        }
        self.spawn(Task::Checkpoint { name: c.name }, After::Nothing)
    }

    /// The selected row's mark, if it can have one.
    fn selected_mark(&self) -> Option<Mark> {
        if let Some(w) = self.selected_worktree() {
            return Some(Mark::Worktree(w.path.clone()));
        }
        self.selected_clone().map(|c| Mark::Clone(c.name.clone()))
    }

    pub fn marked(&self, m: &Mark) -> bool {
        self.list.marks.contains(m)
    }

    fn toggle_mark(&mut self) {
        let Some(m) = self.selected_mark() else {
            return;
        };
        if let Some(i) = self.list.marks.iter().position(|x| *x == m) {
            self.list.marks.remove(i);
        } else {
            self.list.marks.push(m);
        }
    }

    fn mount_selected(&mut self, after: After) -> Vec<Effect> {
        if self.selected_worktree().is_some() {
            self.toast(ToastKind::Info, "a plain git worktree has nothing to mount");
            return vec![];
        }
        let Some(c) = self.selected_clone().cloned() else {
            return vec![];
        };
        if self.busy(&c.name).is_some() {
            return vec![];
        }
        if c.mounted && after == After::Nothing {
            self.toast(ToastKind::Info, format!("{} is already mounted", c.name));
            return vec![];
        }
        self.spawn(Task::Mount { name: c.name }, after)
    }

    /// `U` updates the clone onto the latest base, or finishes an update
    /// stopped on conflicts; `X` undoes a stopped one.
    fn update_selected(&mut self, abort: bool) -> Vec<Effect> {
        if self.selected_worktree().is_some() {
            self.toast(
                ToastKind::Info,
                "update works on clones; c makes this worktree one",
            );
            return vec![];
        }
        let Some(c) = self.selected_clone().cloned() else {
            return vec![];
        };
        if self.busy(&c.name).is_some() {
            return vec![];
        }
        let step = match (abort, c.operation.is_some()) {
            (true, true) => UpdateStep::Abort,
            (true, false) => {
                self.toast(ToastKind::Info, format!("{} has no update to abort", c.name));
                return vec![];
            }
            (false, true) => UpdateStep::Continue,
            (false, false) => UpdateStep::Run,
        };
        self.spawn(Task::Update { name: c.name, step }, After::Nothing)
    }

    /// `R` on a clone stopped on conflicts: hand them to the resolver.
    fn resolve_selected(&mut self) -> Vec<Effect> {
        let Some(c) = self.selected_clone().cloned() else {
            return vec![];
        };
        if c.operation.is_none() {
            self.toast(ToastKind::Info, format!("{} has no conflicts to resolve", c.name));
            return vec![];
        }
        let Some(d) = self.current() else { return vec![] };
        if d.config.update.resolver.is_none() {
            self.toast(ToastKind::Info, "update.resolver is off");
            return vec![];
        }
        vec![Effect::Resolve {
            root: d.root.clone(),
            name: c.name,
        }]
    }

    fn unmount_selected(&mut self) -> Vec<Effect> {
        if self.selected_worktree().is_some() {
            self.toast(ToastKind::Info, "a plain git worktree has nothing to unmount");
            return vec![];
        }
        let Some(c) = self.selected_clone().cloned() else {
            return vec![];
        };
        if self.busy(&c.name).is_some() {
            return vec![];
        }
        if !c.mounted {
            self.toast(ToastKind::Info, format!("{} is not mounted", c.name));
            return vec![];
        }
        self.spawn(Task::Unmount { name: c.name }, After::Nothing)
    }

    pub(crate) fn refresh(&mut self) -> Vec<Effect> {
        if let Some(j) = self.golden_job() {
            let id = j.id;
            self.modal = Some(Modal::Job(id));
            return vec![];
        }
        if self.current().is_none() {
            return vec![];
        }
        if !self.has_golden() {
            self.toast(ToastKind::Info, "no golden image yet: press i to build it");
            return vec![];
        }
        self.spawn(Task::Refresh, After::Nothing)
    }

    /// `x`: stop the refresh running now, ours or the service's.
    pub(crate) fn cancel_refresh(&mut self) -> Vec<Effect> {
        let Some(d) = self.current() else {
            return vec![];
        };
        if self.golden_job().is_none() && d.status.refresh.is_none() {
            self.toast(ToastKind::Info, "no refresh running");
            return vec![];
        }
        vec![Effect::CancelRefresh {
            root: d.status.root.clone(),
        }]
    }

    pub(crate) fn init(&mut self) -> Vec<Effect> {
        if let Some(j) = self.golden_job() {
            let id = j.id;
            self.modal = Some(Modal::Job(id));
            return vec![];
        }
        if self.current().is_none() {
            return vec![];
        }
        if self.background_build().is_some() {
            self.modal = Some(Modal::Background);
            return vec![];
        }
        if self.has_golden() {
            self.toast(ToastKind::Info, "golden image exists; r refreshes it");
            return vec![];
        }
        self.spawn(Task::Init, After::Nothing)
    }

    pub(crate) fn cd_selected(&mut self) -> Vec<Effect> {
        if let Some(w) = self.selected_worktree().cloned() {
            if w.missing {
                self.toast(ToastKind::Warn, format!("{} is gone from disk", w.name));
            } else {
                self.exit = Some(Exit::Cd(w.path));
            }
            return vec![];
        }
        let Some(c) = self.selected_clone().cloned() else {
            return vec![];
        };
        if self.busy(&c.name).is_some() {
            return vec![];
        }
        if c.mounted {
            self.exit = Some(Exit::Cd(c.path));
            vec![]
        } else {
            self.spawn(Task::Mount { name: c.name }, After::Cd)
        }
    }

    fn open_selected(&mut self) -> Vec<Effect> {
        if let Some(w) = self.selected_worktree().cloned() {
            return if w.missing {
                vec![]
            } else {
                vec![Effect::OpenEditor(w.path)]
            };
        }
        let Some(c) = self.selected_clone().cloned() else {
            return vec![];
        };
        if self.busy(&c.name).is_some() {
            return vec![];
        }
        if c.mounted {
            vec![Effect::OpenEditor(c.path)]
        } else {
            self.spawn(Task::Mount { name: c.name }, After::Open)
        }
    }
}

/// What a key does in the main view.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Main {
    /// `x`: stop the running golden build.
    CancelRefresh,
    /// Esc: unmarks the marked rows, else as `Quit`.
    Back,
    /// Clears the filter, else quits.
    Quit,
    Move(isize),
    Page(isize),
    Top,
    Bottom,
    NextRepo,
    PrevRepo,
    /// `1`-`9`: the repo of that number.
    JumpRepo,
    /// `(` `)`: moves the current repo up or down the list.
    MoveRepo(isize),
    Reload,
    New,
    Remove,
    Mark,
    Mount,
    Unmount,
    Update,
    Abort,
    Resolve,
    /// `O`: the repo's own checkout (its root, not a clone) in $EDITOR.
    OpenRepo,
    Refresh,
    Init,
    /// Stop using clove on this repo (`clove deinit --all`).
    Deinit,
    AddRepo,
    Cd,
    Open,
    /// A checkpoint of a clone; a plain worktree becomes a clone.
    Checkpoint,
    Rewind,
    Procs,
    Sessions,
    Fork,
    /// → unfolds the selected clone's forks, ← folds them.
    Fold(bool),
    FoldAll,
    Rename,
    /// Files the clone (or the marked ones) under a group.
    Group,
    Close,
    Filter,
    Help,
    Diff,
    Cleanup,
    Log,
    Trash,
    /// Brings back what the newest undo toast removed.
    Undo,
    Timings,
    Schedule,
    /// Where the repo's disk goes.
    Usage,
    Doctor,
    /// Other computers to open clove on.
    Machines,
    /// Setup suggestions learned from agent sessions.
    Suggest,
    Upgrade,
    /// A private note to the maintainer.
    Feedback,
    Settings,
    /// `<` `>` `{` `}`: move a panel border.
    Resize,
    ResetSizes,
    Watch,
}

use Key::{Any, Ctrl};
use KeyCode::*;

/// In the order the help screen lists them.
pub const MAIN: &[Binding<Main>] = &[
    bind(&[Any(Enter)], "⏎", "cd", Main::Cd)
        .tip("cd into the clone and quit (mounts it first)")
        .help("clones", "⏎", "cd into it and quit"),
    bind(&[Any(Char('n')), Any(Char('a'))], "n", "new", Main::New)
        .tip("new clone on a branch, from the golden image")
        .help("clones", "n", "new clone on a branch"),
    bind(&[Any(Char('d')), Any(Delete)], "d", "remove", Main::Remove)
        .tip("remove the clone (asks first)")
        .help("clones", "d", "remove (asks first)"),
    bind(&[Any(Char(' '))], "space", "mark", Main::Mark).help(
        "clones",
        "space",
        "mark; d removes marked, esc unmarks",
    ),
    bind(&[Any(Char('m'))], "m", "mount", Main::Mount)
        .tip("mount the clone's disk image")
        .help("clones", "m / u", "mount / unmount"),
    bind(&[Any(Char('u'))], "u", "unmount", Main::Unmount)
        .tip("unmount the clone; its files stay in the image"),
    bind(&[Any(Char('U'))], "U", "update", Main::Update)
        .tip("bring the clone onto the latest base, then rerun changed setup steps")
        .help("clones", "U / X", "update to latest base / abort"),
    bind(&[Any(Char('X'))], "X", "abort", Main::Abort)
        .tip("undo the stopped update: the branch goes back where it was"),
    bind(&[Any(Char('R'))], "R", "resolve", Main::Resolve)
        .tip("hand the conflicts to the resolver (update.resolver, claude by default), in this terminal"),
    bind(&[Any(Char('o'))], "o", "open", Main::Open)
        .tip("open the clone in $EDITOR")
        .help("clones", "o", "open in $EDITOR"),
    bind(&[Any(Char('v'))], "v", "changes", Main::Diff).help("clones", "v", "see its changes (diff)"),
    bind(&[Any(Char('p'))], "p", "processes", Main::Procs).help(
        "clones",
        "p",
        "processes using it · stop them",
    ),
    bind(&[Any(Char('J'))], "J", "sessions", Main::Sessions).help(
        "clones",
        "J",
        "agent sessions in it · join one",
    ),
    bind(&[Any(Char('t'))], "t", "timings", Main::Timings).help("clones", "t", "clone and operation timings"),
    bind(&[Any(Char('N'))], "N", "rename", Main::Rename).help(
        "clones",
        "N",
        "rename (its branch may follow)",
    ),
    bind(&[Any(Char('G'))], "G", "group", Main::Group)
        .tip("move the clone (or the marked ones) to a group")
        .help("clones", "G", "move to a group (marked ones too)"),
    bind(&[Any(Char('C'))], "C", "close PR", Main::Close)
        .tip("close its PR on GitHub, then remove it and its branches (asks first)")
        .help("clones", "C", "close PR and remove (asks first)"),
    bind(&[Any(Char('/'))], "/", "filter", Main::Filter)
        .tip("filter clones by name or branch")
        .help("clones", "/", "filter by name or branch"),
    bind(&[Any(Down), Any(Char('j'))], "↑↓", "move", Main::Move(1)).help(
        "clones",
        "↑↓ jk",
        "move · wheel scrolls",
    ),
    bind(&[Any(Up), Any(Char('k'))], "↑", "move", Main::Move(-1)),
    bind(&[Any(PageDown)], "pgdn", "page", Main::Page(1)),
    bind(&[Any(PageUp)], "pgup", "page", Main::Page(-1)),
    bind(&[Any(Home)], "home", "top", Main::Top),
    bind(&[Any(End)], "end", "bottom", Main::Bottom),
    bind(&[Any(Char('c'))], "c", "make clone", Main::Checkpoint).help(
        "checkpoints and forks",
        "c",
        "checkpoint · worktree: make a clone",
    ),
    bind(&[Any(Char('b'))], "b", "rewind", Main::Rewind)
        .tip("put the clone back to one of its checkpoints")
        .help("checkpoints and forks", "b", "rewind to a checkpoint"),
    bind(&[Any(Char('f'))], "f", "fork", Main::Fork).help(
        "checkpoints and forks",
        "f",
        "fork: a new clone, a copy of it now",
    ),
    bind(&[Any(Right)], "←→", "forks", Main::Fold(true))
        .tip("fold or unfold its forks (* all of them)")
        .help("checkpoints and forks", "← → *", "fold / unfold forks · * all"),
    bind(&[Any(Left)], "←", "fold", Main::Fold(false)),
    bind(&[Any(Char('*'))], "*", "all forks", Main::FoldAll),
    bind(&[Any(Char('r'))], "r", "refresh", Main::Refresh)
        .tip("refresh the golden image to the latest base")
        .help("golden image", "r", "refresh to latest base"),
    bind(&[Any(Char('x'))], "x", "cancel refresh", Main::CancelRefresh)
        .tip("stop the refresh running now, yours or the service's; the current image stays")
        .help("golden image", "x", "cancel the running refresh"),
    bind(&[Any(Char('i'))], "i", "init", Main::Init)
        .tip("build the golden image: a checkout of the base with deps warmed")
        .help("golden image", "i", "build it (first time)"),
    bind(&[Any(Char('O'))], "O", "open repo", Main::OpenRepo)
        .tip("open the repo's own checkout (not a clone) in $EDITOR")
        .help("golden image", "O", "open the repo itself in $EDITOR"),
    bind(&[Any(Char('l'))], "l", "watch", Main::Watch).help("golden image", "l", "watch the last operation"),
    bind(&[Any(Char('-'))], "-", "remove repo", Main::Deinit)
        .tip("stop using clove on this repo: every clone, the trash and the golden image (asks first)")
        .help("golden image", "-", "remove this repo from clove (asks first)"),
    bind(&[Any(Tab), Any(Char(']'))], "tab", "repo", Main::NextRepo)
        .tip("next repository (1-9 jumps, [ ] steps)")
        .help("anywhere", "tab [ ] 1-9", "switch repository"),
    bind(&[Any(BackTab), Any(Char('['))], "⇧tab", "repo", Main::PrevRepo),
    bind(
        &[
            Any(Char('1')),
            Any(Char('2')),
            Any(Char('3')),
            Any(Char('4')),
            Any(Char('5')),
            Any(Char('6')),
            Any(Char('7')),
            Any(Char('8')),
            Any(Char('9')),
        ],
        "1-9",
        "repo",
        Main::JumpRepo,
    ),
    bind(&[Any(Char(')'))], ")", "repo down", Main::MoveRepo(1))
        .tip("move this repo down the list, in the app and the CLI too")
        .help("anywhere", "( )", "move this repo up / down the list"),
    bind(&[Any(Char('('))], "(", "repo up", Main::MoveRepo(-1)),
    bind(&[Any(Char('A')), Any(Char('+'))], "A", "add repo", Main::AddRepo).help(
        "anywhere",
        "A",
        "add a repo clove doesn't manage yet",
    ),
    bind(&[Any(Char('s')), Any(Char(','))], "s", "settings", Main::Settings)
        .tip("settings, config files, service, shell integration")
        .help("anywhere", "s", "settings, service"),
    bind(&[Any(Char('g'))], "g", "cleanup", Main::Cleanup)
        .tip("remove clones whose PR is merged, and leftovers")
        .help("anywhere", "g", "cleanup: merged clones/worktrees"),
    bind(&[Any(Char('L'))], "L", "log", Main::Log).help("anywhere", "L", "log: what clove removed, and why"),
    bind(&[Any(Char('T'))], "T", "trash", Main::Trash)
        .tip("removed clones that can come back")
        .help("anywhere", "T", "trash: restore or delete removed clones"),
    bind(&[Any(Char('z'))], "z", "undo", Main::Undo)
        .tip("bring back what was just removed")
        .help("anywhere", "z", "undo a removal while its toast shows"),
    bind(&[Any(Char('w'))], "w", "schedule", Main::Schedule)
        .tip("what clove does on its own, and when it runs next")
        .help("anywhere", "w", "schedule: what runs on its own, and when"),
    bind(&[Any(Char('B'))], "B", "disk usage", Main::Usage)
        .tip("where the repo's disk goes, shared blocks counted once")
        .help("anywhere", "B", "disk usage: where the bytes go"),
    bind(&[Any(Char('D'))], "D", "doctor", Main::Doctor)
        .tip("check the setup: disk images, git, steps, golden image")
        .help("anywhere", "D", "doctor"),
    bind(&[Any(Char('M'))], "M", "machines", Main::Machines)
        .tip("open clove on another computer over ssh")
        .help("anywhere", "M", "machines: clove on another computer"),
    bind(&[Any(Char('I'))], "I", "setup suggestions", Main::Suggest)
        .tip("steps the golden image could run: what agents ran by hand in clones")
        .help("anywhere", "I", "setup suggestions from agent sessions"),
    bind(&[Any(Char('K'))], "K", "upgrade", Main::Upgrade).help(
        "anywhere",
        "K",
        "check for a new clove / upgrade",
    ),
    bind(&[Any(Char('F'))], "F", "feedback", Main::Feedback)
        .tip("send a private note to clove's maintainer")
        .help("anywhere", "F", "send feedback to the maintainer"),
    bind(&[Ctrl(Char('r'))], "ctrl-r", "reload", Main::Reload).help(
        "anywhere",
        "ctrl-r",
        "reload now, recheck PRs",
    ),
    bind(&[Any(Char('q'))], "q", "quit", Main::Quit).help("anywhere", "q esc", "quit"),
    bind(&[Any(Esc)], "esc", "back", Main::Back),
    bind(&[Any(Char('?'))], "?", "help", Main::Help).tip("every key"),
    bind(
        &[Any(Char('<')), Any(Char('>')), Any(Char('{')), Any(Char('}'))],
        "< >",
        "resize",
        Main::Resize,
    )
    .help("panels", "< > / { }", "move the detail / sidebar border"),
    bind(&[Any(Char('='))], "=", "reset sizes", Main::ResetSizes).help(
        "panels",
        "=",
        "reset sizes · or double-click",
    ),
];

/// What a key does while typing the filter; other keys type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Filter {
    Keep,
    Clear,
    Back,
    /// Moves the selection, as in the list.
    Move,
    Erase,
}

pub const FILTER: &[Binding<Filter>] = &[
    bind(&[Any(Enter)], "⏎", "keep", Filter::Keep),
    bind(&[Any(Esc)], "esc", "clear", Filter::Clear),
    bind(
        &[Any(Down), Any(Up), Any(PageUp), Any(PageDown)],
        "↑↓",
        "move",
        Filter::Move,
    ),
    bind(&[Any(Backspace)], "⌫", "erase", Filter::Back),
    bind(&[Ctrl(Char('u'))], "ctrl-u", "clear", Filter::Erase),
];

/// The main view's footer: what the keys do to the selected row first,
/// then the views anywhere. Without `?` and `q`: the footer adds them.
pub fn hints(app: &App) -> Vec<Hint> {
    if app.list.filtering {
        return [Filter::Keep, Filter::Clear, Filter::Move]
            .map(|a| hint(FILTER, a))
            .to_vec();
    }
    let h = |a: Main| hint(MAIN, a);
    let mut v: Vec<Hint> = vec![];
    if app.undo_offer().is_some() {
        v.push(h(Main::Undo));
    }
    if app.golden_job().is_some() || app.background_build().is_some() {
        v.push(h(Main::CancelRefresh));
    }
    if app.current().is_some() && !app.has_golden() {
        let building = app.golden_job().is_some() || app.background_build().is_some();
        v.push(h(if building { Main::Watch } else { Main::Init }));
    } else if !app.list.marks.is_empty() && app.rows() > 0 {
        v.extend([
            h(Main::Remove).label("remove marked"),
            h(Main::Mark),
            h(Main::Back).label("unmark all"),
            h(Main::Filter),
        ]);
    } else if app.selected_worktree().is_some() {
        v.extend([
            h(Main::Cd),
            h(Main::Checkpoint),
            h(Main::Remove),
            h(Main::New),
            h(Main::Open),
            h(Main::Filter),
            h(Main::Mark),
        ]);
    } else if let Some(c) = app.selected_clone() {
        v.push(h(Main::Cd));
        // Early in the bar, so a narrow terminal still shows it.
        if c.mounted {
            v.push(h(Main::Diff));
        }
        if app.procs_of(&c.name).is_some_and(|p| !p.is_empty()) {
            v.push(h(Main::Procs));
        }
        if app.sessions_of(&c.name).is_some_and(|l| !l.is_empty()) {
            v.push(h(Main::Sessions));
        }
        v.extend([h(Main::New), h(Main::Remove)]);
        v.push(if c.mounted {
            h(Main::Unmount)
        } else {
            h(Main::Mount)
        });
        if c.operation.is_some() {
            v.extend([
                h(Main::Resolve),
                h(Main::Update)
                    .label("continue")
                    .tip("finish the update once the conflicts are fixed and added"),
                h(Main::Abort),
            ]);
        } else {
            v.push(h(Main::Update));
        }
        if c.checkpoints > 0 {
            v.push(h(Main::Rewind));
        }
        if app.tree().get(app.list.selected).is_some_and(|r| r.forks > 0) {
            v.push(h(Main::Fold(true)));
        }
        v.extend([h(Main::Refresh), h(Main::Open), h(Main::Filter), h(Main::Mark)]);
    } else if app.current().is_some() {
        v.extend([h(Main::New), h(Main::Refresh)]);
        if !app.list.filter.is_empty() {
            v.push(h(Main::Back).label("clear filter"));
        }
    }
    if app.repos.len() > 1 {
        v.push(h(Main::NextRepo));
    }
    v.extend([
        h(Main::Settings),
        h(Main::Cleanup),
        h(Main::Log),
        h(Main::Timings),
        h(Main::Schedule),
        h(Main::Doctor),
        h(Main::AddRepo),
    ]);
    if app.current().is_some_and(|d| !d.trash.is_empty()) {
        let at = v.len() - 5;
        v.insert(at, h(Main::Trash));
    }
    if app.setup_report().is_some_and(|r| !r.suggestions.is_empty()) {
        let at = v.len() - 2;
        v.insert(at, h(Main::Suggest));
    }
    v
}

/// What the footer ends with in the main view.
pub fn tail() -> Vec<Hint> {
    vec![hint(MAIN, Main::Help), hint(MAIN, Main::Quit)]
}
