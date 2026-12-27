//! App state, the queries on it, and the dispatch of input and worker messages
//! to the views (list.rs, modals/). Pure: side effects come back as
//! [`Effect`]s for the runtime to perform, so tests drive this directly.

use crate::lineage::{self, Folds, TreeRow};
use crate::modals::help::help_key;
use crate::modals::settings::ConfigWrite;
use crate::model::*;
use crate::panes::{Panes, SplitId};
use clove_core::{CloneInfo, OtherWorktree};
use ratatui::crossterm::event::{
    Event as TermEvent, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent,
    MouseEventKind,
};
use ratatui::layout::Position;
use std::collections::HashMap;
use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq)]
pub enum Effect {
    /// Reload status and clones for the current repo.
    Load,
    /// Linux: add the /etc/fstab line with sudo (the screen goes to sudo's
    /// prompt), then preview `then` again.
    AddFstab {
        root: PathBuf,
        then: PathBuf,
    },
    /// Linux: add the /etc/fstab line if missing (as AddFstab), then move
    /// the drifted clones to clone_root.
    MoveLiveIn {
        root: PathBuf,
    },
    /// Read git refs for completion.
    LoadRefs,
    /// Ask GitHub which clones' PRs are merged (in the background).
    /// `force` asks GitHub even when a recent check is cached (ctrl-r).
    CheckPrs {
        force: bool,
    },
    /// Run job `id` (its task lives on the job) on a background thread.
    Spawn {
        id: u64,
        root: Option<PathBuf>,
    },
    OpenEditor(PathBuf),
    /// Open a config file in $EDITOR, creating it from a template if missing,
    /// then reload.
    EditConfig(PathBuf),
    /// Write or remove one setting in one config file, then toast the result.
    SetConfig(ConfigWrite),
    /// Persist panel sizes.
    SaveLayout,
    /// Persist the order of the repos (`clove_core::repo_order`).
    SaveRepoOrder(Vec<PathBuf>),
    /// Files clones under a group, or takes them out of theirs, then reloads.
    SetGroup {
        root: PathBuf,
        clones: Vec<String>,
        group: Option<String>,
    },
    /// Look for git repos clove doesn't manage yet.
    FindRepos,
    /// Work out what `init` would do for this path.
    PreviewInit(PathBuf),
    /// Before the first build: set `clone_root` in your config for the repo
    /// (None resets it), then preview `then` again.
    SetLiveIn {
        root: PathBuf,
        name: String,
        value: Option<String>,
        then: PathBuf,
    },
    /// Suspend the TUI and run the conflict resolver (`update.resolver`) in
    /// a clone stopped on conflicts, then reload.
    Resolve {
        root: PathBuf,
        name: String,
    },
    /// Read a clone's changes for the diff view.
    LoadDiff {
        root: PathBuf,
        name: String,
    },
    /// Ask for the latest release: from the shared cache unless `force`.
    CheckUpgrade {
        force: bool,
    },
    /// Read the details that go with feedback.
    LoadFeedbackDetails,
    /// Read a clone's checkpoints for the rewind picker.
    LoadCheckpoints {
        root: PathBuf,
        name: String,
    },
    /// Read the refresh another process runs, and its log.
    LoadRefresh {
        root: PathBuf,
    },
    /// Scan the processes using the repo's mounted clones.
    LoadProcs {
        root: PathBuf,
    },
    /// Read the machine's and the repo's timers.
    LoadSchedule {
        root: PathBuf,
    },
    /// Measure the repo's disk usage.
    LoadUsage {
        root: PathBuf,
    },
    /// Read what a clone (or "golden") holds, by kind and folder.
    LoadUsageInside {
        root: PathBuf,
        what: String,
    },
    /// Refresh the agent-session index and link the repo's clones.
    LoadSessions {
        root: PathBuf,
    },
    /// Read the repo's setup suggestions from its clones' agent sessions.
    LoadSuggestions {
        root: PathBuf,
    },
    /// Hand the terminal to an agent rejoining session `id`; back when it exits.
    Resume {
        id: String,
    },
    /// Ask the golden build running for this repo (ours or another
    /// process's) to stop.
    CancelRefresh {
        root: PathBuf,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub enum Exit {
    Quit,
    Cd(PathBuf),
    /// cd to the path, then run `clove <args>` there (removing the clone the
    /// shell was standing in, which keeps its volume busy).
    CdThen(PathBuf, Vec<String>),
    /// Open the TUI on that machine over ssh, then come back here.
    On(String),
}

/// Reload interval while the filesystem watcher runs: it covers clones, the
/// golden image and fetches; this catches the rest (dirty trees, mounts).
pub const RELOAD_MS: u64 = 15_000;
/// Reload interval without a watcher.
pub const RELOAD_UNWATCHED_MS: u64 = 3000;
/// Reload interval while clone statuses are being asked in the background.
pub const PENDING_RELOAD_MS: u64 = 500;
/// How often an open TUI looks for PR news. Cheap: the answer comes from the
/// service's cache, and GitHub is asked only when no check is five minutes old
/// (no service running).
pub const PR_CHECK_MS: u64 = 60 * 1000;
/// How often the processes using clones are scanned (one lsof, ~130ms on
/// macOS) while the main view shows and the terminal has focus.
pub const PROCS_MS: u64 = 10_000;
/// The same while the processes list is open.
pub const PROCS_OPEN_MS: u64 = 3000;
/// How often agent sessions are relinked (a warm index refresh: ~20ms)
/// while the main view shows and the terminal has focus.
pub const SESSIONS_MS: u64 = 60_000;
/// The same while the sessions list is open (live markers move).
pub const SESSIONS_OPEN_MS: u64 = 10_000;
/// How often the setup suggestions are read again: only logs that changed
/// are, but a busy agent's log changes all the time.
pub const SUGGEST_MS: u64 = 15 * 60 * 1000;
/// How often an open TUI looks for a new clove (clove-core caches the check
/// for 5 minutes).
pub const UPGRADE_CHECK_MS: u64 = 5 * 60 * 1000;
const DOUBLE_CLICK_MS: u64 = 400;

pub struct App {
    pub repos: Vec<RepoTab>,
    pub repo_idx: usize,
    pub data: HashMap<PathBuf, RepoData>,
    pub errors: HashMap<PathBuf, String>,
    /// Startup problem shown when there is no repo at all.
    pub notice: Option<String>,
    /// When to load, scan and check again.
    pub poll: Polling,
    /// The clone list's cursor, marks, filter and scroll.
    pub list: ListView,
    pub mouse: Mouse,
    /// Git refs of the repo, for branch completion and name checks.
    pub branches: Branches,
    pub modal: Option<Modal>,
    /// What the last frame drew: where to click, tooltips, page sizes.
    pub drawn: crate::ui::Drawn,
    pub jobs: Vec<Job>,
    pub(crate) next_id: u64,
    pub toasts: Vec<Toast>,
    pub now_ms: u64,
    pub now_unix: u64,
    pub exit: Option<Exit>,
    /// Quit asked while operations run: exit once they finish.
    pub quitting: bool,
    /// Resizable splits and their sizes.
    pub panes: Panes,
    /// Where `clove` was started: the shell's directory.
    pub start_dir: PathBuf,
    /// The shell integration is there to cd on exit.
    pub integrated: bool,
    /// Launchd agents installed; None until the first load.
    pub service: Option<bool>,
    /// Newest removal seen per repo, to announce auto-prunes that happen
    /// while the TUI is open.
    pub seen_removal: HashMap<PathBuf, u64>,
    /// Whether coding agents know clove; None when there are none (or before
    /// the first load).
    pub agents: Option<clove_core::agents::State>,
    /// Split or unified, wrap, sort and grouping of the diff view.
    pub diff_prefs: crate::diffview::DiffPrefs,
    /// The latest release and how clove was installed; None until asked.
    pub upgrade: Option<Box<clove_core::upgrade::Status>>,
    /// The version an upgrade from here installed: this process is older.
    pub upgraded_to: Option<String>,
    /// Fork lineages opened or closed by hand, per repo.
    pub folds: HashMap<PathBuf, Folds>,
    /// The processes using each mounted clone, per repo, from the last scan.
    pub procs: HashMap<PathBuf, Procs>,
    /// Agent sessions linked to each clone, per repo.
    pub sessions: HashMap<PathBuf, clove_core::sessions::Links>,
    /// Setup suggestions, per repo.
    pub suggestions: HashMap<PathBuf, clove_core::suggest::Report>,
    /// The tail of the current repo's background refresh log.
    pub refresh_log: Vec<String>,
    /// The feedback form as it was closed, until it's sent.
    pub feedback_draft: Option<crate::modals::feedback::FeedbackForm>,
    /// What goes with feedback; None until read.
    pub feedback_details: Option<String>,
}

/// When to load, scan and check again: what ran last, and what runs now.
#[derive(Debug, Default)]
pub struct Polling {
    pub loading: bool,
    /// A reload was asked for while one was in flight (it may predate a change).
    pub reload_queued: bool,
    pub loaded_ms: Option<u64>,
    /// A filesystem watcher tells us about changes (`Msg::FsChanged`).
    pub watching: bool,
    /// Watch targets from the last load of the current repo, for the runtime to apply.
    pub watch: Option<Vec<clove_core::watch::Target>>,
    /// When each repo's PRs were last checked.
    pub prs_checked: HashMap<PathBuf, u64>,
    /// When the TUI last asked for a new clove (see `UPGRADE_CHECK_MS`).
    pub upgrade_checked_ms: Option<u64>,
    /// When the current repo's processes were last scanned; None: scan now.
    pub procs_ms: Option<u64>,
    pub procs_loading: bool,
    /// When a background refresh of the current repo was last read.
    pub refresh_ms: Option<u64>,
    pub refresh_loading: bool,
    /// When the current repo's sessions were last linked; None: now.
    pub sessions_ms: Option<u64>,
    pub sessions_loading: bool,
    /// When the current repo's setup suggestions were last read; None: now.
    pub suggest_ms: Option<u64>,
    pub suggest_loading: bool,
    /// The terminal has focus (terminals that don't say count as focused).
    pub focused: bool,
}

#[derive(Debug, Default)]
pub struct ListView {
    pub selected: usize,
    /// Rows marked with space in the current repo; `d` removes them together.
    pub marks: Vec<Mark>,
    pub scroll: Smooth,
    /// Scroll of the plain-worktrees panel.
    pub wt_scroll: Smooth,
    pub filter: String,
    pub filtering: bool,
    /// Select this clone once it shows up in a load.
    pub pending_select: Option<String>,
}

/// The mouse between events: where it rests, and what it drags.
#[derive(Debug, Default)]
pub struct Mouse {
    /// Where the mouse is, for hover feedback.
    pub hover: Option<Position>,
    /// When the mouse came to rest where it is (tooltips wait for it).
    pub hover_ms: u64,
    /// A key or click hid the tooltip until the mouse moves again.
    pub tip_hidden: bool,
    /// The split whose divider the mouse is dragging.
    pub dragging: Option<SplitId>,
    /// The last click on a row (when, which), to see a double click.
    pub last_click: Option<(u64, usize)>,
}

#[derive(Debug, Default)]
pub struct Branches {
    /// The repo they were read from.
    pub root: Option<PathBuf>,
    pub refs: Vec<GitRef>,
    /// Branch suggestions for a new clone (see `Clove::branch_candidates`).
    pub candidates: Vec<clove_core::BranchCandidate>,
}

impl App {
    pub fn new(repos: Vec<RepoTab>, repo_idx: usize) -> Self {
        Self {
            repo_idx: repo_idx.min(repos.len().saturating_sub(1)),
            repos,
            data: HashMap::new(),
            errors: HashMap::new(),
            notice: None,
            modal: None,
            poll: Polling {
                focused: true,
                ..Default::default()
            },
            list: ListView::default(),
            mouse: Mouse::default(),
            branches: Branches::default(),
            drawn: Default::default(),
            jobs: vec![],
            next_id: 1,
            toasts: vec![],
            now_ms: 0,
            now_unix: 0,
            exit: None,
            quitting: false,
            panes: Panes::default(),
            start_dir: PathBuf::new(),
            integrated: false,
            service: None,
            agents: None,
            upgrade: None,
            upgraded_to: None,
            diff_prefs: Default::default(),
            seen_removal: HashMap::new(),
            folds: HashMap::new(),
            procs: HashMap::new(),
            sessions: HashMap::new(),
            suggestions: HashMap::new(),
            refresh_log: vec![],
            feedback_draft: None,
            feedback_details: None,
        }
    }

    // ---- queries -------------------------------------------------------

    pub fn repo(&self) -> Option<&RepoTab> {
        self.repos.get(self.repo_idx)
    }

    pub fn root(&self) -> Option<PathBuf> {
        self.repo().map(|r| r.root.clone())
    }

    pub fn current(&self) -> Option<&RepoData> {
        self.repo().and_then(|r| self.data.get(&r.root))
    }

    pub fn current_error(&self) -> Option<&String> {
        self.repo().and_then(|r| self.errors.get(&r.root))
    }

    /// The PR the last check found for a clone of the current repo.
    pub fn pr_of(&self, name: &str) -> Option<&clove_core::Pr> {
        self.current()?.prs.get(name)?.pr.as_ref()
    }

    pub fn has_golden(&self) -> bool {
        self.current().is_some_and(|d| d.status.golden.is_some())
    }

    /// The clones listed, in list order: forks under their parent, folded
    /// lineages without theirs.
    pub fn visible(&self) -> Vec<&CloneInfo> {
        self.tree().into_iter().map(|r| r.clone).collect()
    }

    /// The clone rows with their place in the fork tree.
    pub fn tree(&self) -> Vec<TreeRow<'_>> {
        let Some(d) = self.current() else {
            return vec![];
        };
        let empty = Folds::default();
        let folds = self.folds.get(&d.root).unwrap_or(&empty);
        lineage::tree_rows(&d.clones, &self.list.filter.to_lowercase(), folds)
    }

    /// Some clone of the current repo has a fork listed: the list draws a tree.
    pub fn has_forks(&self) -> bool {
        self.current()
            .is_some_and(|d| lineage::Forest::new(&d.clones).has_forks())
    }

    /// Forks of clone `name` at any depth, deepest first.
    pub fn forks_of(&self, name: &str) -> Vec<String> {
        self.current()
            .map(|d| lineage::Forest::new(&d.clones).forks_of(name))
            .unwrap_or_default()
    }

    pub fn selected_clone(&self) -> Option<&CloneInfo> {
        self.visible().get(self.list.selected).copied()
    }

    /// Plain git worktrees matching the filter; they list after the clones.
    pub fn visible_worktrees(&self) -> Vec<&OtherWorktree> {
        let Some(d) = self.current() else {
            return vec![];
        };
        let q = self.list.filter.to_lowercase();
        d.worktrees
            .iter()
            .filter(|w| {
                q.is_empty()
                    || w.name.to_lowercase().contains(&q)
                    || w.branch.as_deref().is_some_and(|b| b.to_lowercase().contains(&q))
            })
            .collect()
    }

    /// Selection indexes run over the clones, then the worktrees.
    pub fn selected_worktree(&self) -> Option<&OtherWorktree> {
        let n = self.visible().len();
        self.list
            .selected
            .checked_sub(n)
            .and_then(|i| self.visible_worktrees().get(i).copied())
    }

    /// Selectable rows: clones and plain worktrees.
    pub fn rows(&self) -> usize {
        self.visible().len() + self.visible_worktrees().len()
    }

    /// The running job on a plain worktree of the current repo.
    pub fn busy_worktree(&self, path: &std::path::Path) -> Option<&Job> {
        let root = self.repo()?.root.clone();
        self.running()
            .find(|j| j.repo == root && j.worktree() == Some(path))
    }

    pub fn job(&self, id: u64) -> Option<&Job> {
        self.jobs.iter().find(|j| j.id == id)
    }

    pub(crate) fn job_mut(&mut self, id: u64) -> Option<&mut Job> {
        self.jobs.iter_mut().find(|j| j.id == id)
    }

    pub fn running(&self) -> impl Iterator<Item = &Job> {
        self.jobs.iter().filter(|j| j.running())
    }

    /// The running job working on clone `name` in the current repo.
    pub fn busy(&self, name: &str) -> Option<&Job> {
        let root = self.repo()?.root.clone();
        self.running()
            .find(|j| j.repo == root && (j.target() == Some(name) || j.forks().iter().any(|f| f == name)))
    }

    /// A golden build of the current repo another process runs (the
    /// service, a terminal): only its status shows it.
    pub fn background_build(&self) -> Option<&clove_core::RefreshProgress> {
        if self.golden_job().is_some() {
            return None;
        }
        self.current()?.status.refresh.as_ref()
    }

    /// A running init/refresh on the current repo.
    pub fn golden_job(&self) -> Option<&Job> {
        let root = self.repo()?.root.clone();
        self.running()
            .find(|j| j.repo == root && matches!(j.task, Task::Init | Task::Refresh))
    }

    /// Time to ask GitHub again about the current repo's PRs.
    pub fn needs_pr_check(&self) -> bool {
        let Some(d) = self.current() else {
            return false;
        };
        (!d.clones.is_empty() || !d.worktrees.is_empty())
            && self
                .poll
                .prs_checked
                .get(&d.root)
                .is_none_or(|t| self.now_ms.saturating_sub(*t) >= PR_CHECK_MS)
    }

    pub fn needs_upgrade_check(&self) -> bool {
        self.poll
            .upgrade_checked_ms
            .is_none_or(|t| self.now_ms.saturating_sub(t) >= UPGRADE_CHECK_MS)
    }

    /// The newer release to offer, unless this session already installed it.
    pub fn upgrade_available(&self) -> Option<&str> {
        let u = self.upgrade.as_ref()?;
        let v = u.latest.as_ref()?.version.as_str();
        (u.available && self.upgraded_to.is_none()).then_some(v)
    }

    /// `K`: upgrade when a newer clove is known, else check now.
    pub fn upgrade_key(&mut self) -> Vec<Effect> {
        if self.running().any(|j| matches!(j.task, Task::Upgrade)) {
            self.toast(ToastKind::Info, "already upgrading: l shows it");
            return vec![];
        }
        if let Some(v) = &self.upgraded_to {
            let v = v.clone();
            self.toast(
                ToastKind::Info,
                format!("clove {v} is installed: quit and reopen to use it"),
            );
            return vec![];
        }
        if self.upgrade_available().is_some() {
            return self.spawn(Task::Upgrade, After::Nothing);
        }
        self.toast(ToastKind::Info, "checking for a new clove…");
        vec![Effect::CheckUpgrade { force: true }]
    }

    pub fn needs_reload(&self) -> bool {
        // Statuses shown from the saved copy: pick up git's answers soon.
        let pending = self
            .current()
            .is_some_and(|d| d.clones.iter().any(|c| c.status_pending));
        let every = if pending {
            PENDING_RELOAD_MS
        } else if self.poll.watching {
            RELOAD_MS
        } else {
            RELOAD_UNWATCHED_MS
        };
        !self.poll.loading
            && self.repo().is_some()
            && self
                .poll
                .loaded_ms
                .is_none_or(|t| self.now_ms.saturating_sub(t) >= every)
    }

    /// Time to scan processes again: the main view or the processes list
    /// shows, the terminal has focus, and a clone is mounted. Paused otherwise.
    pub fn needs_procs(&self) -> bool {
        let every = match &self.modal {
            None => PROCS_MS,
            Some(Modal::Procs(_)) => PROCS_OPEN_MS,
            Some(_) => return false,
        };
        self.poll.focused
            && !self.poll.procs_loading
            && self.current().is_some_and(|d| d.clones.iter().any(|c| c.mounted))
            && self
                .poll
                .procs_ms
                .is_none_or(|t| self.now_ms.saturating_sub(t) >= every)
    }

    /// Time to relink agent sessions: like `needs_procs`, slower.
    pub fn needs_sessions(&self) -> bool {
        let every = match &self.modal {
            None => SESSIONS_MS,
            Some(Modal::Sessions(_)) => SESSIONS_OPEN_MS,
            Some(_) => return false,
        };
        self.poll.focused
            && !self.poll.sessions_loading
            && self.current().is_some_and(|d| !d.clones.is_empty())
            && self
                .poll
                .sessions_ms
                .is_none_or(|t| self.now_ms.saturating_sub(t) >= every)
    }

    /// Time to read the setup suggestions again: on opening them, then
    /// every [`SUGGEST_MS`] while the main view shows.
    pub fn needs_suggestions(&self) -> bool {
        matches!(&self.modal, None | Some(Modal::Suggest(_)))
            && self.poll.focused
            && !self.poll.suggest_loading
            && self
                .current()
                .is_some_and(|d| !d.clones.is_empty() || matches!(self.modal, Some(Modal::Suggest(_))))
            && self
                .poll
                .suggest_ms
                .is_none_or(|t| self.now_ms.saturating_sub(t) >= SUGGEST_MS)
    }

    /// The agent sessions linked to clone `name` of the current repo, once linked.
    pub fn sessions_of(&self, name: &str) -> Option<&Vec<clove_core::sessions::Link>> {
        self.sessions.get(&self.repo()?.root)?.get(name)
    }

    /// The processes using clone `name` of the current repo, once scanned.
    pub fn procs_of(&self, name: &str) -> Option<&Vec<clove_core::CloneProcess>> {
        self.procs.get(&self.repo()?.root)?.get(name)
    }

    /// The ones that make a clone "in use": not helpers clove stops itself.
    pub fn busy_procs(&self, name: &str) -> Option<Vec<&clove_core::CloneProcess>> {
        Some(self.procs_of(name)?.iter().filter(|p| !p.helper).collect())
    }

    // ---- notifications -------------------------------------------------

    pub fn toast(&mut self, kind: ToastKind, text: impl Into<String>) {
        let text: String = text.into();
        self.toasts.retain(|t| t.text != text);
        self.toasts.push(Toast {
            kind,
            text,
            born_ms: self.now_ms,
            undo: None,
        });
        if self.toasts.len() > 4 {
            self.toasts.remove(0);
        }
    }

    /// A toast whose `z` brings removed clones back from the trash.
    pub fn toast_undo(&mut self, text: String, undo: Undo) {
        self.toast(ToastKind::Ok, text.clone());
        if let Some(t) = self.toasts.iter_mut().rev().find(|t| t.text == text) {
            t.undo = Some(undo);
        }
    }

    pub fn undo_offer(&self) -> Option<&Undo> {
        self.toasts.iter().rev().find_map(|t| t.undo.as_ref())
    }

    /// `z`: restores what the newest undo toast removed.
    pub(crate) fn undo(&mut self) -> Vec<Effect> {
        let Some(i) = self.toasts.iter().rposition(|t| t.undo.is_some()) else {
            return vec![];
        };
        let Some(u) = self.toasts.remove(i).undo else {
            return vec![];
        };
        let mut fx = vec![];
        for query in u.names {
            fx.extend(self.spawn_at(
                Some(u.root.clone()),
                u.repo.clone(),
                Task::Restore { query },
                After::Nothing,
            ));
        }
        fx
    }

    /// Whether removals in the current repo go to the trash.
    pub fn trash_on(&self) -> bool {
        self.current().is_some_and(|d| d.config.trash.keep_secs > 0)
    }

    /// Advances animations and expires toasts. Returns true while anything moves.
    /// How long the event loop may sleep before the next frame: short while
    /// something scrolls, a spinner's frame while something runs, else idle.
    pub fn tick_ms(&mut self) -> u64 {
        if self.advance() {
            40
        } else if self.waiting() {
            crate::theme::SPINNER_MS
        } else {
            250
        }
    }

    /// Steps smooth scrolls and drops expired toasts; true while one moves.
    fn advance(&mut self) -> bool {
        let now = self.now_ms;
        self.toasts.retain(|t| now.saturating_sub(t.born_ms) < t.ttl_ms());
        let mut moving = self.list.scroll.tick();
        moving |= self.list.wt_scroll.tick();
        for j in &mut self.jobs {
            moving |= j.scroll.tick();
        }
        if let Some(Modal::Doctor(d)) = &mut self.modal {
            moving |= d.scroll.tick();
        }
        if let Some(Modal::Settings(v)) = &mut self.modal {
            moving |= v.scroll.tick();
        }
        if let Some(Modal::Schedule(v)) = &mut self.modal {
            moving |= v.scroll.tick();
        }
        if let Some(Modal::Usage(v)) = &mut self.modal {
            moving |= match &mut v.inside {
                Some(i) => i.scroll.tick(),
                None => v.scroll.tick(),
            };
        }
        moving
    }

    /// Advances animations one frame; true while anything still needs frames.
    #[cfg(test)]
    pub fn animate(&mut self) -> bool {
        self.advance() || self.waiting()
    }

    /// Something shows progress or is about to change: toasts, jobs, a load,
    /// a tooltip on its way.
    fn waiting(&self) -> bool {
        !self.toasts.is_empty()
            || self.running().next().is_some()
            || self.poll.loading
            || self.tip_pending()
            || matches!(&self.modal, Some(Modal::Diff(v)) if v.busy())
            || matches!(&self.modal, Some(Modal::Usage(v)) if v.busy())
            || matches!(&self.modal, Some(Modal::Schedule(v)) if v.schedule.is_none())
    }

    /// A tooltip may be about to show: keep redrawing so it appears on time.
    fn tip_pending(&self) -> bool {
        self.mouse.hover.is_some()
            && !self.mouse.tip_hidden
            && self.now_ms.saturating_sub(self.mouse.hover_ms) <= crate::tooltip::DELAY_MS
    }

    /// Jumps every animation to its end (tests, and after a resize).
    pub fn settle(&mut self) {
        self.list.scroll.snap();
        self.list.wt_scroll.snap();
        for j in &mut self.jobs {
            j.scroll.snap();
        }
        if let Some(Modal::Doctor(d)) = &mut self.modal {
            d.scroll.snap();
        }
        if let Some(Modal::Settings(v)) = &mut self.modal {
            v.scroll.snap();
        }
        if let Some(Modal::Schedule(v)) = &mut self.modal {
            v.scroll.snap();
        }
        if let Some(Modal::Usage(v)) = &mut self.modal {
            v.scroll.snap();
            if let Some(i) = &mut v.inside {
                i.scroll.snap();
            }
        }
    }

    /// Keeps what a frame drew for input, and the scroll offsets it settled.
    pub fn end_frame(&mut self, mut drawn: crate::ui::Drawn) {
        let s = std::mem::take(&mut drawn.scrolled);
        if let Some(x) = s.list {
            self.list.scroll = x;
        }
        if let Some(x) = s.worktrees {
            self.list.wt_scroll = x;
        }
        if let Some((id, x)) = s.job
            && let Some(j) = self.job_mut(id)
        {
            j.scroll = x;
        }
        match (&mut self.modal, s.modal) {
            (Some(Modal::Settings(v)), Some(x)) => v.scroll = x,
            (Some(Modal::Doctor(v)), Some(x)) => v.scroll = x,
            (Some(Modal::Removals(v) | Modal::Stats(v)), Some(x)) => v.scroll = x,
            (Some(Modal::Trash(v)), Some(x)) => v.scroll = x,
            (Some(Modal::Schedule(v)), Some(x)) => v.scroll = x,
            (Some(Modal::Usage(v)), Some(x)) => match &mut v.inside {
                Some(i) => i.scroll = x,
                None => v.scroll = x,
            },
            _ => {}
        }
        self.drawn = drawn;
    }

    pub fn on_msg(&mut self, msg: Msg) -> Vec<Effect> {
        match msg {
            Msg::Done(id, res) => {
                let fx = self.on_done(id, res);
                if self.quitting && self.running().next().is_none() {
                    self.exit = Some(Exit::Quit);
                }
                return fx;
            }
            Msg::Event(id, ev) => self.on_event(id, ev),
            Msg::Loaded {
                root,
                data,
                repos,
                service,
                agents,
            } => {
                self.service = Some(service);
                self.agents = agents;
                self.on_loaded(root, data, repos);
            }
            Msg::Preview(d) => {
                if !self.data.contains_key(&d.root) {
                    self.apply_data(*d);
                }
            }
            Msg::FsChanged => {
                if self.poll.loading {
                    self.poll.reload_queued = true;
                } else {
                    self.poll.loaded_ms = None;
                }
            }
            Msg::PrsChecked => self.poll.loaded_ms = None,
            Msg::GcProgress(p) => {
                if let Some(Modal::Gc(g)) = &mut self.modal
                    && g.running
                {
                    g.progress = Some(p);
                }
            }
            Msg::AgentsUpdated(u) => {
                self.toast(ToastKind::Info, u.message());
                self.poll.loaded_ms = None;
            }
            Msg::Upgrade { status, forced } => self.on_upgrade_status(status, forced),
            Msg::FeedbackDetails(d) => self.feedback_details = Some(d),
            Msg::Refs {
                root,
                refs,
                candidates,
            } => {
                self.branches.root = Some(root);
                self.branches.refs = refs;
                self.branches.candidates = candidates;
                self.refs_changed_for_fork();
            }
            Msg::Procs { root, result } => self.on_procs(root, result),
            Msg::Refresh {
                root,
                progress,
                log,
                ended,
            } => self.on_refresh(root, progress, log, ended),
            Msg::Sessions { root, result } => self.on_sessions(root, result),
            Msg::Usage { root, result } => self.on_usage(root, result),
            Msg::Schedule { root, result } => self.on_schedule(root, result),
            Msg::UsageInside { root, what, result } => self.on_usage_inside(root, what, result),
            Msg::Suggestions { root, result } => self.on_suggestions(root, result),
            Msg::Checkpoints { root, name, result } => self.on_checkpoints(root, name, result),
            Msg::Diff { root, name, result } => self.on_diff(root, name, result),
            Msg::DiffHighlighted => {}
            Msg::ReposFound(found) => self.on_repos_found(found),
            Msg::InitPreview { path, result } => self.on_init_preview(path, result),
        }
        vec![]
    }

    fn on_loaded(&mut self, root: PathBuf, data: Result<Box<RepoData>, String>, repos: Vec<RepoTab>) {
        self.poll.loading = false;
        // A load for a repo we switched away from: reload the current one now.
        let current = self.repo().is_some_and(|r| r.root == root);
        self.poll.loaded_ms = (current && !self.poll.reload_queued).then_some(self.now_ms);
        self.poll.reload_queued = false;
        self.merge_repos(repos);
        match data {
            Ok(d) => {
                self.errors.remove(&root);
                self.apply_data(*d);
            }
            Err(e) => {
                self.errors.insert(root, e);
            }
        }
    }

    /// The latest release; said out loud when asked for (`K`).
    fn on_upgrade_status(&mut self, status: Box<clove_core::upgrade::Status>, forced: bool) {
        if forced {
            match (&status.error, &status.latest) {
                (Some(e), _) => self.toast(ToastKind::Err, format!("couldn't check for a new clove: {e}")),
                (None, Some(l)) if status.available => self.toast(
                    ToastKind::Info,
                    format!("clove {} is available: K upgrades", l.version),
                ),
                _ => self.toast(ToastKind::Ok, format!("clove {} is up to date", status.current)),
            }
        }
        self.upgrade = Some(status);
    }

    /// Stores freshly loaded data, keeping the selection on the same clone.
    pub fn apply_data(&mut self, mut d: RepoData) {
        clove_core::groups::sort_by_group(&mut d.clones);
        let is_current = self.repo().is_some_and(|r| r.root == d.root);
        if is_current {
            self.poll.watch = Some(d.watch.clone());
        }
        let keep = self.selected_clone().map(|c| c.name.clone());
        let keep_wt = self.selected_worktree().map(|w| w.path.clone());
        if let Some(t) = self.repos.iter_mut().find(|t| t.root == d.root) {
            t.summary = Some(d.summary.clone());
        }
        let newest = d.history.first().map_or(0, |e| e.at);
        if let Some(prev) = self.seen_removal.insert(d.root.clone(), newest) {
            let fresh: Vec<String> = d
                .history
                .iter()
                .take_while(|e| e.at > prev)
                .filter(|e| e.by == clove_core::history::By::AutoPrune)
                .map(|e| e.summary(self.now_unix))
                .collect();
            for s in fresh {
                self.toast(ToastKind::Info, s);
            }
        }
        self.data.insert(d.root.clone(), d);
        if !is_current {
            return;
        }
        let want = self.list.pending_select.take().or(keep);
        let vis = self.visible();
        if let Some(w) = want
            && let Some(i) = vis.iter().position(|c| c.name == w)
        {
            self.list.selected = i;
        } else if let Some(p) = keep_wt
            && let Some(i) = self.visible_worktrees().iter().position(|w| w.path == p)
        {
            self.list.selected = vis.len() + i;
        }
        let n = self.rows();
        self.list.selected = self.list.selected.min(n.saturating_sub(1));
        // Marks on rows that went away go too.
        if let Some(d) = self.current() {
            let live = |m: &Mark| match m {
                Mark::Clone(n) => d.clones.iter().any(|c| &c.name == n),
                Mark::Worktree(p) => d.worktrees.iter().any(|w| &w.path == p),
            };
            let marks: Vec<Mark> = self.list.marks.iter().filter(|m| live(m)).cloned().collect();
            self.list.marks = marks;
        }
    }

    /// Takes the repos in clove's order (another surface may have moved one)
    /// with their fresh summaries, and stays on the same repo. A repo clove
    /// doesn't list yet (opened from inside it, before init) stays first.
    fn merge_repos(&mut self, repos: Vec<RepoTab>) {
        let current = self.root();
        let mut old = std::mem::take(&mut self.repos);
        let mut merged = Vec::with_capacity(repos.len());
        for mut r in repos {
            if let Some(i) = old.iter().position(|x| x.root == r.root) {
                let x = old.remove(i);
                if r.summary.is_none() {
                    r.summary = x.summary;
                }
            }
            merged.push(r);
        }
        old.extend(merged);
        self.repos = old;
        if let Some(i) = current.and_then(|c| self.repos.iter().position(|r| r.root == c)) {
            self.repo_idx = i;
        }
    }

    // ---- input ---------------------------------------------------------

    pub fn on_input(&mut self, ev: TermEvent) -> Vec<Effect> {
        if matches!(ev, TermEvent::Key(_) | TermEvent::Paste(_)) {
            self.mouse.tip_hidden = true;
        }
        match ev {
            TermEvent::FocusGained => {
                self.poll.focused = true;
                vec![]
            }
            TermEvent::FocusLost => {
                self.poll.focused = false;
                vec![]
            }
            TermEvent::Key(k) if k.kind != KeyEventKind::Release => self.on_key(k),
            TermEvent::Mouse(m) => self.on_mouse(m),
            TermEvent::Paste(s) => {
                if let Some(Modal::New(_)) = &self.modal {
                    self.new_paste(&s);
                } else if let Some(Modal::AddRepo(_)) = &self.modal {
                    self.add_repo_paste(&s);
                } else if self.list.filtering {
                    self.list.filter.extend(s.chars().filter(|c| !c.is_control()));
                    self.list.selected = 0;
                }
                vec![]
            }
            _ => vec![],
        }
    }

    pub fn on_key(&mut self, k: KeyEvent) -> Vec<Effect> {
        if k.code == KeyCode::Char('c') && k.modifiers.contains(KeyModifiers::CONTROL) {
            self.request_quit();
            return vec![];
        }
        if self.modal.is_some() {
            return self.on_modal_key(k);
        }
        if self.list.filtering {
            return self.on_filter_key(k);
        }
        self.on_main_key(k)
    }

    /// Quits now, or once running operations finish: killing a refresh or a
    /// clone halfway leaves leftovers. Asking twice quits regardless.
    pub fn request_quit(&mut self) {
        let running: Vec<String> = self.running().map(|j| j.title()).collect();
        if running.is_empty() || self.quitting {
            self.exit = Some(Exit::Quit);
            return;
        }
        self.quitting = true;
        let what = match running.as_slice() {
            [one] => one.clone(),
            many => format!("{} operations", many.len()),
        };
        self.toast(
            ToastKind::Warn,
            format!("waiting for {what} to finish; q again quits now"),
        );
    }

    pub(crate) fn on_modal_key(&mut self, k: KeyEvent) -> Vec<Effect> {
        let Some(modal) = self.modal.take() else {
            return vec![];
        };
        let (keep, effects) = match modal {
            Modal::Help => help_key(k),
            Modal::New(f) => self.new_form_key(f, k),
            Modal::Remove(f) => self.remove_form_key(f, k),
            Modal::Adopt(f) => self.adopt_key(f, k),
            Modal::Rewind(v) => self.rewind_key(v, k),
            Modal::Procs(v) => self.procs_key(v, k),
            Modal::Sessions(v) => self.sessions_key(v, k),
            Modal::Fork(f) => self.fork_key_input(f, k),
            Modal::Rename(f) => self.rename_key(f, k),
            Modal::Close(f) => self.close_key(f, k),
            Modal::Deinit(v) => self.deinit_key(v, k),
            Modal::Gc(g) => self.gc_key(g, k),
            Modal::Doctor(d) => self.doctor_key(d, k),
            Modal::Machines(v) => self.machines_key(v, k),
            Modal::Feedback(f) => self.feedback_key(f, k),
            Modal::Group(p) => self.group_key(p, k),
            Modal::Suggest(v) => self.suggest_key(v, k),
            Modal::Removals(v) => self.removals_key(v, k),
            Modal::Trash(v) => self.trash_key(v, k),
            Modal::Stats(v) => self.stats_key(v, k),
            Modal::Usage(v) => self.usage_key(v, k),
            Modal::Schedule(v) => self.schedule_key(v, k),
            Modal::ResolveOffer(o) => self.resolve_offer_key(o, k),
            Modal::AutostashOffer(o) => self.autostash_offer_key(o, k),
            Modal::Settings(v) => self.settings_key(v, k),
            Modal::Diff(v) => self.diff_key(v, k),
            Modal::Job(id) => self.job_key(id, k),
            Modal::Background => self.background_key(k),
            Modal::AddRepo(v) => self.add_repo_key(v, k),
        };
        // A handler may have opened another modal (or exited); don't clobber it.
        if self.modal.is_none() {
            self.modal = keep;
        }
        effects
    }

    fn on_mouse(&mut self, m: MouseEvent) -> Vec<Effect> {
        let pos = Position::new(m.column, m.row);
        if !matches!(m.kind, MouseEventKind::Moved | MouseEventKind::Drag(_)) {
            self.mouse.tip_hidden = true;
        }
        let hit = self
            .drawn
            .hits
            .iter()
            .rev()
            .find(|(r, _)| r.contains(pos))
            .map(|(_, h)| *h);
        match m.kind {
            MouseEventKind::ScrollUp | MouseEventKind::ScrollDown => {
                let d: isize = if m.kind == MouseEventKind::ScrollUp { -1 } else { 1 };
                // The wheel goes to the innermost scrollable region under it.
                let target = self
                    .drawn
                    .hits
                    .iter()
                    .rev()
                    .find(|(r, h)| {
                        r.contains(pos)
                            && matches!(
                                h,
                                Hit::ScrollList
                                    | Hit::ScrollLog
                                    | Hit::ScrollDoctor
                                    | Hit::ScrollRemovals
                                    | Hit::ScrollSettings
                                    | Hit::ScrollDiff
                                    | Hit::ScrollDiffList
                            )
                    })
                    .map(|(_, h)| *h);
                match target {
                    Some(Hit::ScrollList) if self.modal.is_none() => self.move_sel(d),
                    Some(Hit::ScrollLog) => self.job_wheel(d),
                    Some(Hit::ScrollSettings) => self.settings_wheel(d),
                    Some(h @ (Hit::ScrollDiff | Hit::ScrollDiffList)) => {
                        self.diff_wheel(h == Hit::ScrollDiffList, d)
                    }
                    Some(Hit::ScrollRemovals) if matches!(self.modal, Some(Modal::Usage(_))) => {
                        self.usage_wheel(d)
                    }
                    Some(Hit::ScrollRemovals) if matches!(self.modal, Some(Modal::Schedule(_))) => {
                        self.schedule_wheel(d)
                    }
                    Some(Hit::ScrollRemovals) => self.removals_wheel(d),
                    Some(Hit::ScrollDoctor) => self.doctor_wheel(d),
                    _ => {}
                }
                vec![]
            }
            MouseEventKind::Down(MouseButton::Left) => match hit {
                Some(Hit::Key(code, mods)) => self.on_key(KeyEvent::new(code, mods)),
                Some(Hit::Dismiss) => self.on_key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE)),
                Some(Hit::Repo(i)) if self.modal.is_none() => self.switch_repo(i),
                Some(Hit::Row(i)) if self.modal.is_none() => {
                    let double = self
                        .mouse
                        .last_click
                        .is_some_and(|(t, r)| r == i && self.now_ms.saturating_sub(t) < DOUBLE_CLICK_MS);
                    self.list.selected = i;
                    self.mouse.last_click = Some((self.now_ms, i));
                    if double {
                        self.mouse.last_click = None;
                        return self.cd_selected();
                    }
                    vec![]
                }
                Some(Hit::DiffEntry(i)) => {
                    self.diff_entry_click(i);
                    vec![]
                }
                Some(Hit::Suggestion(i)) => {
                    self.new_suggestion_click(i);
                    vec![]
                }
                Some(Hit::Field(i)) => {
                    self.new_field_click(i);
                    vec![]
                }
                Some(Hit::SettingsRow(a)) => {
                    self.settings_row_click(a);
                    vec![]
                }
                Some(Hit::SettingsLayer(l)) => {
                    self.settings_layer_click(l);
                    vec![]
                }
                Some(Hit::RemoveRow(item)) => {
                    self.remove_row_click(item);
                    vec![]
                }
                Some(Hit::RenameRow(item)) => self.rename_row_click(item),
                Some(Hit::CloseRow(item)) => self.close_row_click(item),
                Some(Hit::Candidate(i)) => self.add_repo_click(i),
                Some(Hit::Toast(i)) => {
                    if i < self.toasts.len() {
                        self.toasts.remove(i);
                    }
                    vec![]
                }
                Some(Hit::Divider(id, pane)) => {
                    match self.panes.get_mut(id).press(pane, pos, self.now_ms) {
                        crate::split::Press::Reset => return vec![Effect::SaveLayout],
                        crate::split::Press::Drag => self.mouse.dragging = Some(id),
                    }
                    vec![]
                }
                _ => vec![],
            },
            MouseEventKind::Drag(MouseButton::Left) if self.mouse.dragging.is_some() => {
                self.mouse.hover = Some(pos);
                if let Some(id) = self.mouse.dragging {
                    self.panes.get_mut(id).drag_to(pos);
                }
                vec![]
            }
            MouseEventKind::Up(MouseButton::Left) if self.mouse.dragging.is_some() => {
                self.mouse.hover = Some(pos);
                match self.mouse.dragging.take() {
                    Some(id) if self.panes.get_mut(id).release() => vec![Effect::SaveLayout],
                    _ => vec![],
                }
            }
            MouseEventKind::Moved | MouseEventKind::Drag(_) => {
                // Moving within what a showing or pending tooltip is about keeps it.
                let same_tip = !self.mouse.tip_hidden
                    && self
                        .mouse
                        .hover
                        .and_then(|h| self.drawn.tips.iter().rev().find(|(r, _)| r.contains(h)))
                        .is_some_and(|(r, _)| r.contains(pos));
                if self.mouse.hover != Some(pos) && !same_tip {
                    self.mouse.hover_ms = self.now_ms;
                    self.mouse.tip_hidden = false;
                }
                self.mouse.hover = Some(pos);
                vec![]
            }
            _ => vec![],
        }
    }
}
