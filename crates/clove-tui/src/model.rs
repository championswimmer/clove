//! Plain data the UI renders: repos, tasks and jobs, toasts, which modal is
//! open (each modal's state lives in its module). No I/O here.

use crate::fmt::plural;
use clove_core::doctor::Check;
use clove_core::settings::Layer;
use clove_core::{
    CloneInfo, Config, GoldenMeta, MergeCheck, NewOptions, RemoveOptions, RepoStatus, RepoSummary,
};
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use std::collections::BTreeMap;
use std::path::PathBuf;

use crate::modals::adopt::AdoptForm;
use crate::modals::close::{CloseForm, CloseItem};
use crate::modals::doctor::DoctorView;
use crate::modals::fork::ForkForm;
use crate::modals::gc::GcView;
use crate::modals::log::RemovalsView;
use crate::modals::new::NewForm;
use crate::modals::procs::ProcsView;
use crate::modals::remove::{RemoveForm, RemoveItem};
use crate::modals::rename::{RenameForm, RenameItem};
use crate::modals::resolve::ResolveOffer;
use crate::modals::rewind::RewindView;
use crate::modals::sessions::SessionsView;
use crate::modals::settings::{SettingsAction, SettingsView};
use crate::modals::trash::TrashView;

#[derive(Debug, Clone, PartialEq)]
pub struct RepoTab {
    pub name: String,
    pub root: PathBuf,
    /// Clone counts and golden state for the sidebar; None until loaded.
    pub summary: Option<RepoSummary>,
    /// Its repo group: the sidebar shows a heading where a group starts.
    pub group: Option<String>,
}

#[derive(Debug, Clone)]
pub struct RepoData {
    pub root: PathBuf,
    pub status: RepoStatus,
    pub clones: Vec<CloneInfo>,
    /// Plain git worktrees clove didn't make (see `Clove::other_worktrees`).
    pub worktrees: Vec<clove_core::OtherWorktree>,
    pub config: Config,
    /// The last PR check per clone (`clove prune`, the service, or cleanup here).
    pub prs: BTreeMap<String, MergeCheck>,
    pub summary: RepoSummary,
    /// What to watch on disk to see this repo change.
    pub watch: Vec<clove_core::watch::Target>,
    /// Editable settings with their value per config layer.
    pub fields: Vec<clove_core::settings::FieldState>,
    /// Recent removals, newest first (`clove log`).
    pub history: Vec<clove_core::history::Removed>,
    /// Removed clones that can come back, newest first (`clove trash`).
    pub trash: Vec<clove_core::TrashItem>,
    /// Clone creations with their timings, newest first (`clove stats`).
    pub created: Vec<clove_core::stats::Created>,
    /// Golden image builds, newest first.
    pub golden_builds: Vec<clove_core::stats::GoldenBuild>,
    pub operations: Vec<clove_core::stats::OperationStat>,
    /// Each group's colour name (`clove_core::groups::COLORS`).
    pub group_colors: BTreeMap<String, String>,
}

pub use clove_core::{GitRef, RefKind};

/// Work for a background thread.
#[derive(Debug, Clone)]
pub enum Task {
    Init,
    Refresh,
    New(NewOptions),
    Remove {
        name: String,
        opts: RemoveOptions,
    },
    /// Removes `forks` one after the other (deepest first), then `name`.
    RemoveTree {
        name: String,
        opts: RemoveOptions,
        forks: Vec<String>,
    },
    /// Freezes the clone as it is now (`clove checkpoint`).
    Checkpoint {
        name: String,
    },
    /// Puts the clone back to checkpoint `id`; `force` even while in use.
    Rewind {
        name: String,
        id: String,
        force: bool,
    },
    /// Stops processes using clone `name`: `pids`, or all it may when None;
    /// `kill`: SIGKILL what still runs after the grace period.
    StopProcs {
        name: String,
        pids: Option<Vec<i32>>,
        kill: bool,
    },
    /// A new clone `name`, a copy of `from` as it is now.
    Fork {
        from: String,
        name: String,
    },
    Mount {
        name: String,
    },
    Unmount {
        name: String,
    },
    /// `git worktree remove` on a plain worktree (`name` is for display).
    RemoveWorktree {
        path: PathBuf,
        name: String,
        delete_branch: bool,
        /// `git worktree remove --force`: discards uncommitted changes.
        force: bool,
        /// Lift its `git worktree lock` first.
        unlock: bool,
    },
    /// Close the clone's PR, remove it and its branches (`clove close`).
    Close {
        name: String,
        opts: clove_core::CloseOptions,
    },
    /// Give a clone a new name; its branch follows unless `keep_branch`.
    /// With `branch`, the branch gets that name; `to` the clone's own name
    /// renames only the branch.
    Rename {
        name: String,
        to: String,
        keep_branch: bool,
        branch: Option<String>,
        /// Rename even while processes use it.
        force: bool,
    },
    /// Turn a plain worktree into a clone on its branch.
    Adopt {
        path: PathBuf,
        name: String,
    },
    /// Brings a clone back from the trash (`clove restore`): `query` is an
    /// entry id or a clone name.
    Restore {
        query: String,
    },
    /// Deletes these trash entries for good; none: the whole trash.
    PurgeTrash {
        ids: Vec<String>,
    },
    /// Leftovers, merged clones and merged worktrees; `apply` removes them.
    Gc {
        apply: bool,
    },
    /// Deletes local branches the user ticked in cleanup.
    RemoveBranches {
        names: Vec<String>,
    },
    /// Removes a clone cleanup found busy, unmounting it anyway.
    ForceRemove {
        name: String,
    },
    /// What `clove deinit --all` would remove, and the work it would lose.
    DeinitPlan,
    /// `clove deinit --all`: every clone, the trash, then the golden image.
    Deinit {
        force: bool,
    },
    /// Linux: clones drifted from clone_root; remove them and the golden
    /// image, then build it again there (`Clove::move_live_in`).
    MoveLiveIn,
    Doctor,
    Service {
        install: bool,
    },
    /// `clove update`: bring the clone onto the latest base, or finish or
    /// undo one stopped on conflicts.
    Update {
        name: String,
        step: UpdateStep,
    },
    /// Teach coding agents clove (`clove agents install`), or take it out.
    Agents {
        install: bool,
    },
    /// Add the shell integration line to the user's rc file.
    ShellInstall,
    /// `clove upgrade`: Homebrew upgrade of clove (and the app), service restart.
    Upgrade,
    /// `clove feedback`: post a note to the maintainer.
    Feedback(Box<clove_core::feedback::Feedback>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpdateStep {
    Run,
    /// Run, setting uncommitted changes aside and reapplying them after.
    Autostash,
    Continue,
    Abort,
}

/// What to do once a mount finishes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum After {
    Nothing,
    Cd,
    Open,
}

#[derive(Debug, Clone)]
pub enum Outcome {
    Golden(GoldenMeta),
    Clone(CloneInfo),
    Removed,
    /// In use (by these); removed once nothing uses it.
    RemovedWhenFree(Vec<String>),
    Mounted(PathBuf),
    Unmounted,
    Gc(Cleanup),
    BranchesRemoved(clove_core::BranchRemoval),
    Doctor(Vec<Check>),
    Service(bool),
    Agents {
        state: Option<clove_core::agents::State>,
        install: bool,
        opencode_skipped: bool,
        skipped_foreign: usize,
        /// Symlinks clove won't write through.
        skipped_links: usize,
    },
    /// None after an abort.
    Updated(Option<clove_core::update::Update>),
    /// The rc file that now loads the integration, and whether it changed.
    ShellInstalled(PathBuf, bool),
    Upgraded(clove_core::upgrade::Upgraded),
    Checkpointed(clove_core::CheckpointInfo),
    Rewound(clove_core::Rewound),
    Forked(CloneInfo),
    Renamed(Box<clove_core::Renamed>),
    Closed(Box<clove_core::Closed>),
    Stopped(clove_core::Stopped),
    Restored(Box<clove_core::Restored>),
    Purged(Vec<clove_core::TrashItem>),
    DeinitPlan(Box<clove_core::DeinitPlan>),
    Deinited(clove_core::DeinitAll),
    /// The feedback service took the note.
    FeedbackSent,
}

pub use clove_core::Cleanup;

/// A task's failure: what to show, and the refusal behind it when the UI
/// acts on it (offering force on a busy rewind).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskError {
    pub message: String,
    pub refusal: Option<clove_core::Refusal>,
}

impl From<anyhow::Error> for TaskError {
    fn from(e: anyhow::Error) -> Self {
        Self {
            message: clove_core::user_message(&e),
            refusal: clove_core::Refusal::of(&e).cloned(),
        }
    }
}

impl From<String> for TaskError {
    fn from(message: String) -> Self {
        Self {
            message,
            refusal: None,
        }
    }
}

impl From<&str> for TaskError {
    fn from(message: &str) -> Self {
        message.to_string().into()
    }
}

pub enum Msg {
    /// Something the current repo is made of changed on disk.
    FsChanged,
    Loaded {
        root: PathBuf,
        data: Result<Box<RepoData>, String>,
        repos: Vec<RepoTab>,
        /// Whether the launchd agents are installed.
        service: bool,
        /// Whether coding agents know clove; None when none is installed.
        agents: Option<clove_core::agents::State>,
    },
    Refs {
        root: PathBuf,
        refs: Vec<GitRef>,
        /// Existing branches worth offering for a new clone.
        candidates: Vec<clove_core::BranchCandidate>,
    },
    /// A background PR check finished; reload to show it.
    PrsChecked,
    /// How far cleanup's PR check is.
    GcProgress(clove_core::prune::CheckProgress),
    /// A repo's setup suggestions, read from its clones' agent sessions.
    Suggestions {
        root: PathBuf,
        result: Result<clove_core::suggest::Report, String>,
    },
    /// A first load's list without git status, while the full one runs.
    Preview(Box<RepoData>),
    Event(u64, clove_core::Event),
    Done(u64, Result<Outcome, TaskError>),
    /// A clone's diff, read and parsed; highlighting continues in the background.
    Diff {
        root: PathBuf,
        name: String,
        result: crate::diffview::DiffResult,
    },
    /// Another file of an open diff got its syntax colours.
    DiffHighlighted,
    /// Git repos clove could start managing (add-repo dialog).
    ReposFound(Vec<clove_core::RepoCandidate>),
    /// What `init` would do for a path (add-repo dialog).
    InitPreview {
        path: PathBuf,
        result: Result<clove_core::InitPreview, String>,
    },
    /// A clone's checkpoints, for the rewind picker.
    Checkpoints {
        root: PathBuf,
        name: String,
        result: Result<Vec<clove_core::CheckpointInfo>, String>,
    },
    /// The refresh another process runs on repo `root`, its log tail, and
    /// how the last one ended once none runs.
    Refresh {
        root: PathBuf,
        progress: Option<clove_core::RefreshProgress>,
        log: Vec<String>,
        ended: Option<clove_core::RefreshRun>,
    },
    /// The processes using each mounted clone of repo `root`.
    Procs {
        root: PathBuf,
        result: Result<Procs, String>,
    },
    /// The agent sessions linked to each clone of repo `root`.
    Sessions {
        root: PathBuf,
        result: Result<clove_core::sessions::Links, String>,
    },
    /// The machine's and repo `root`'s timers (`clove schedule`).
    Schedule {
        root: PathBuf,
        result: Result<Box<clove_core::schedule::Schedule>, String>,
    },
    /// The repo's disk usage (`clove du`).
    Usage {
        root: PathBuf,
        result: Result<Box<clove_core::RepoUsage>, String>,
    },
    /// What a clone or the golden image holds (`clove du --inside`).
    UsageInside {
        root: PathBuf,
        what: String,
        result: Result<Box<clove_core::Inside>, String>,
    },
    /// A newer clove refreshed the agent setup clove had written.
    AgentsUpdated(clove_core::agent_update::Updated),
    /// The latest release, asked for when `forced`, else maybe from the cache.
    Upgrade {
        status: Box<clove_core::upgrade::Status>,
        forced: bool,
    },
    /// What `clove_core::feedback::details` says, for the feedback form.
    FeedbackDetails(String),
}

/// A scroll offset that eases toward its target a few frames at a time.
#[derive(Debug, Clone, Copy, Default)]
pub struct Smooth {
    pos: f32,
    target: usize,
}

impl Smooth {
    pub fn target(&self) -> usize {
        self.target
    }
    pub fn set(&mut self, t: usize) {
        self.target = t;
    }
    pub fn offset(&self) -> usize {
        self.pos.round().max(0.0) as usize
    }
    pub fn snap(&mut self) {
        self.pos = self.target as f32;
    }
    /// Advances one frame. Returns true while still moving.
    pub fn tick(&mut self) -> bool {
        let t = self.target as f32;
        let d = t - self.pos;
        if d.abs() <= 0.5 {
            self.pos = t;
            return false;
        }
        let step = d * 0.45;
        self.pos += if step.abs() < 0.5 { 0.5 * d.signum() } else { step };
        true
    }
    /// Keeps `idx` inside a viewport of `h` rows over `len` rows.
    pub fn follow(&mut self, idx: usize, h: usize, len: usize) {
        if h == 0 {
            return;
        }
        let mut t = self.target;
        if idx < t {
            t = idx;
        } else if idx >= t + h {
            t = idx + 1 - h;
        }
        self.target = t.min(len.saturating_sub(h));
    }
    pub fn clamp(&mut self, h: usize, len: usize) {
        self.target = self.target.min(len.saturating_sub(h));
        let max = len.saturating_sub(h) as f32;
        if self.pos > max {
            self.pos = max;
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum StepState {
    /// Planned, not started (a background build's steps).
    Pending,
    Running {
        since_ms: u64,
    },
    Done {
        ms: f64,
    },
    Skipped {
        reason: String,
    },
    Failed,
}

#[derive(Debug, Clone)]
pub struct StepRow {
    pub name: String,
    pub state: StepState,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogKind {
    Out,
    Warn,
    Info,
}

#[derive(Debug, Clone)]
pub struct LogLine {
    pub step: Option<String>,
    pub text: String,
    pub kind: LogKind,
}

pub const LOG_CAP: usize = 5000;

#[derive(Debug, Clone)]
pub struct Job {
    pub id: u64,
    pub task: Task,
    pub after: After,
    pub repo: PathBuf,
    pub repo_name: String,
    pub started_ms: u64,
    pub ended_ms: Option<u64>,
    pub steps: Vec<StepRow>,
    pub log: Vec<LogLine>,
    /// Lines dropped from the front once the log hit [`LOG_CAP`].
    pub log_dropped: usize,
    /// One-line summary once finished.
    pub result: Option<Result<String, String>>,
    /// Worktree of a clone this job created.
    pub path: Option<PathBuf>,
    pub scroll: Smooth,
    pub follow: bool,
}

impl Task {
    /// Works on the machine, not on a repo: runs with no repo, and reloads none.
    pub fn global(&self) -> bool {
        matches!(
            self,
            Task::Doctor
                | Task::Service { .. }
                | Task::Agents { .. }
                | Task::ShellInstall
                | Task::Upgrade
                | Task::Feedback(_)
        )
    }
}

impl Job {
    pub fn running(&self) -> bool {
        self.ended_ms.is_none()
    }

    pub fn title(&self) -> String {
        match &self.task {
            Task::Init => "build golden image".into(),
            Task::MoveLiveIn => "move clones".into(),
            Task::Refresh => "refresh golden image".into(),
            Task::New(o) => match (&o.branch, &o.name) {
                (Some(b), _) => format!("new clone {b}"),
                (None, Some(n)) => format!("new clone {n}"),
                (None, None) => "new clone".into(),
            },
            Task::Remove { name, .. } => format!("remove {name}"),
            Task::RemoveTree { name, forks, .. } => {
                format!("remove {name} and {} fork{}", forks.len(), plural(forks.len()))
            }
            Task::Checkpoint { name } => format!("checkpoint {name}"),
            Task::Rewind { name, id, .. } => format!("rewind {name} to {id}"),
            Task::Fork { from, name } => format!("fork {from} as {name}"),
            Task::Rename {
                name,
                to,
                branch: Some(b),
                ..
            } if to == name => format!("rename the branch of {name} to {b}"),
            Task::Rename { name, to, .. } => format!("rename {name} to {to}"),
            Task::Close { name, .. } => format!("close the PR of {name} and remove it"),
            Task::StopProcs { name, pids: None, .. } => format!("stop processes in {name}"),
            Task::StopProcs {
                name, pids: Some(p), ..
            } if p.len() == 1 => format!("stop pid {} in {name}", p[0]),
            Task::StopProcs {
                name, pids: Some(p), ..
            } => format!("stop {} processes in {name}", p.len()),
            Task::RemoveWorktree { name, .. } => format!("remove worktree {name}"),
            Task::Adopt { name, .. } => format!("make {name} a clone"),
            Task::Mount { name } => format!("mount {name}"),
            Task::Unmount { name } => format!("unmount {name}"),
            Task::Restore { query } => format!("restore {query}"),
            Task::PurgeTrash { ids } if ids.is_empty() => "empty the trash".into(),
            Task::PurgeTrash { ids } => format!("delete {} from the trash", ids.join(", ")),
            Task::Gc { apply: false } => "scan for leftovers".into(),
            Task::Gc { apply: true } => "clean leftovers".into(),
            Task::ForceRemove { name } => format!("force remove {name}"),
            Task::RemoveBranches { names } => {
                format!(
                    "delete {} branch{}",
                    names.len(),
                    if names.len() == 1 { "" } else { "es" }
                )
            }
            Task::DeinitPlan => "check the clones before removing the repo".into(),
            Task::Deinit { .. } => "remove the repo from clove".into(),
            Task::Doctor => "doctor".into(),
            Task::Service { install: true } => "install the service".into(),
            Task::Service { install: false } => "remove the service".into(),
            Task::Update {
                name,
                step: UpdateStep::Run | UpdateStep::Autostash,
            } => format!("update {name}"),
            Task::Update {
                name,
                step: UpdateStep::Continue,
            } => format!("continue updating {name}"),
            Task::Update {
                name,
                step: UpdateStep::Abort,
            } => format!("abort updating {name}"),
            Task::Agents { install: true } => "teach coding agents clove".into(),
            Task::Agents { install: false } => "remove clove from agent instructions".into(),
            Task::ShellInstall => "install shell integration".into(),
            Task::Upgrade => "upgrade clove".into(),
            Task::Feedback(_) => "send feedback".into(),
        }
    }

    /// Short verb for a spinner next to a clone row.
    pub fn verb(&self) -> &'static str {
        match &self.task {
            Task::Remove { .. }
            | Task::RemoveTree { .. }
            | Task::RemoveWorktree { .. }
            | Task::ForceRemove { .. } => "removing",
            Task::Close { .. } => "closing",
            Task::Checkpoint { .. } => "checkpointing",
            Task::Rewind { .. } => "rewinding",
            Task::Fork { .. } => "forking",
            Task::StopProcs { .. } => "stopping",
            Task::Adopt { .. } => "adopting",
            Task::Rename { .. } => "renaming",
            Task::Mount { .. } => "mounting",
            Task::Unmount { .. } => "unmounting",
            Task::New(_) => "creating",
            Task::Update { .. } => "updating",
            Task::Restore { .. } => "restoring",
            _ => "working",
        }
    }

    /// Clone this job works on, if any.
    pub fn target(&self) -> Option<&str> {
        match &self.task {
            Task::Remove { name, .. }
            | Task::RemoveTree { name, .. }
            | Task::ForceRemove { name }
            | Task::Checkpoint { name }
            | Task::Rewind { name, .. }
            | Task::StopProcs { name, .. }
            | Task::Fork { from: name, .. }
            | Task::Rename { name, .. }
            | Task::Close { name, .. }
            | Task::Mount { name }
            | Task::Unmount { name }
            | Task::Update { name, .. } => Some(name),
            _ => None,
        }
    }

    /// Forks this job removes along with its target.
    pub fn forks(&self) -> &[String] {
        match &self.task {
            Task::RemoveTree { forks, .. } => forks,
            _ => &[],
        }
    }

    /// Plain worktree this job works on, if any.
    pub fn worktree(&self) -> Option<&std::path::Path> {
        match &self.task {
            Task::RemoveWorktree { path, .. } | Task::Adopt { path, .. } => Some(path),
            _ => None,
        }
    }

    /// What the job works on, for messages: a clone or worktree name.
    pub fn subject(&self) -> &str {
        match &self.task {
            Task::RemoveWorktree { name, .. } | Task::Adopt { name, .. } => name,
            _ => self.target().unwrap_or(""),
        }
    }

    /// Jobs with steps and output worth watching get the progress view.
    pub fn has_progress(&self) -> bool {
        matches!(
            self.task,
            Task::Init | Task::Refresh | Task::MoveLiveIn | Task::New(_) | Task::Adopt { .. } | Task::Upgrade
        )
    }

    pub fn elapsed_ms(&self, now_ms: u64) -> u64 {
        self.ended_ms.unwrap_or(now_ms).saturating_sub(self.started_ms)
    }

    pub fn current_step(&self) -> Option<&StepRow> {
        self.steps
            .iter()
            .rev()
            .find(|s| matches!(s.state, StepState::Running { .. }))
    }

    pub fn push_log(&mut self, line: LogLine) {
        self.log.push(line);
        if self.log.len() > LOG_CAP {
            let n = self.log.len() - LOG_CAP;
            self.log.drain(..n);
            self.log_dropped += n;
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToastKind {
    Ok,
    Info,
    Warn,
    Err,
}

#[derive(Debug, Clone)]
pub struct Toast {
    pub kind: ToastKind,
    pub text: String,
    pub born_ms: u64,
    /// Removed clones `z` brings back from the trash while it shows.
    pub undo: Option<Undo>,
}

/// What an undo toast restores.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Undo {
    pub root: PathBuf,
    pub repo: String,
    pub names: Vec<String>,
}

impl Toast {
    pub fn ttl_ms(&self) -> u64 {
        match self.kind {
            ToastKind::Err => 9000,
            ToastKind::Warn => 7000,
            _ if self.undo.is_some() => 9000,
            _ => 4000,
        }
    }
}

/// A single-line text field.
#[derive(Debug, Clone, Default)]
pub struct Input {
    pub text: String,
    /// Cursor position in chars.
    pub cursor: usize,
}

impl Input {
    pub fn new(s: &str) -> Self {
        Self {
            text: s.to_string(),
            cursor: s.chars().count(),
        }
    }
    fn byte(&self, ch: usize) -> usize {
        self.text
            .char_indices()
            .nth(ch)
            .map(|(i, _)| i)
            .unwrap_or(self.text.len())
    }
    pub fn insert(&mut self, c: char) {
        let b = self.byte(self.cursor);
        self.text.insert(b, c);
        self.cursor += 1;
    }
    pub fn backspace(&mut self) {
        if self.cursor > 0 {
            self.cursor -= 1;
            let b = self.byte(self.cursor);
            self.text.remove(b);
        }
    }
    pub fn delete(&mut self) {
        if self.cursor < self.text.chars().count() {
            let b = self.byte(self.cursor);
            self.text.remove(b);
        }
    }
    pub fn left(&mut self) {
        self.cursor = self.cursor.saturating_sub(1);
    }
    pub fn right(&mut self) {
        self.cursor = (self.cursor + 1).min(self.text.chars().count());
    }
    pub fn home(&mut self) {
        self.cursor = 0;
    }
    pub fn end(&mut self) {
        self.cursor = self.text.chars().count();
    }
    pub fn set(&mut self, s: &str) {
        *self = Self::new(s);
    }
    /// Line editing: cursor moves, deletions, ctrl-a/e/u/w and typing. None
    /// for keys it leaves alone; Some(true) for those that edit the text.
    pub fn edit(&mut self, k: KeyEvent) -> Option<bool> {
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        let (moved, edited) = (Some(false), Some(true));
        match k.code {
            KeyCode::Left => self.left(),
            KeyCode::Right => self.right(),
            KeyCode::Home => self.home(),
            KeyCode::End => self.end(),
            KeyCode::Char('a') if ctrl => self.home(),
            KeyCode::Char('e') if ctrl => self.end(),
            KeyCode::Backspace => {
                self.backspace();
                return edited;
            }
            KeyCode::Delete => {
                self.delete();
                return edited;
            }
            KeyCode::Char('u') if ctrl => {
                self.set("");
                return edited;
            }
            KeyCode::Char('w') if ctrl => {
                self.delete_word();
                return edited;
            }
            KeyCode::Char(c) if !ctrl => {
                self.insert(c);
                return edited;
            }
            _ => return None,
        }
        moved
    }
    /// Deletes the word before the cursor (ctrl-w).
    pub fn delete_word(&mut self) {
        let chars: Vec<char> = self.text.chars().collect();
        let mut i = self.cursor;
        while i > 0 && chars[i - 1] == ' ' {
            i -= 1;
        }
        while i > 0 && !matches!(chars[i - 1], ' ' | '/' | '-' | '_') {
            i -= 1;
        }
        if i == self.cursor && i > 0 {
            i -= 1;
        }
        let rest: String = chars[self.cursor..].iter().collect();
        self.text = chars[..i].iter().collect::<String>() + &rest;
        self.cursor = i;
    }
}

/// A row marked for removal in the list (space).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Mark {
    Clone(String),
    Worktree(PathBuf),
}

/// Processes by clone name.
pub type Procs = BTreeMap<String, Vec<clove_core::CloneProcess>>;

#[derive(Debug, Clone)]
pub enum Modal {
    Help,
    ResolveOffer(ResolveOffer),
    /// An update found uncommitted changes: autostash this once?
    AutostashOffer(crate::modals::autostash::AutostashOffer),
    Removals(RemovalsView),
    /// Removed clones that can come back (`clove trash`).
    Trash(TrashView),
    /// Operation timings (`clove stats`), scrolled like the removals.
    Stats(RemovalsView),
    /// Where the repo's disk goes (`clove du`).
    Usage(Box<crate::modals::usage::UsageView>),
    /// What clove does on its own, and when (`clove schedule`).
    Schedule(Box<crate::modals::schedule::ScheduleView>),
    New(NewForm),
    Remove(RemoveForm),
    Rename(RenameForm),
    Close(CloseForm),
    /// Stop using clove on the repo (`clove deinit --all`).
    Deinit(crate::modals::deinit::DeinitView),
    Adopt(AdoptForm),
    Rewind(RewindView),
    Procs(ProcsView),
    Sessions(SessionsView),
    Fork(ForkForm),
    Gc(GcView),
    Doctor(DoctorView),
    /// A private note to the maintainer (`F`).
    Feedback(crate::modals::feedback::FeedbackForm),
    /// Other computers to open clove on (`M`).
    Machines(crate::modals::machines::MachinesView),
    /// Files clones under a group (`G`).
    Group(crate::modals::group::GroupPicker),
    Suggest(crate::modals::suggest::SuggestView),
    Settings(SettingsView),
    /// A clone's changes against its base.
    Diff(Box<crate::diffview::DiffView>),
    Job(u64),
    /// The steps and log of a refresh another process runs.
    Background,
    AddRepo(Box<crate::add_repo::AddRepo>),
}

/// A clickable or scrollable region recorded while drawing.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Hit {
    Repo(usize),
    Row(usize),
    /// Acts as if this key was pressed.
    Key(KeyCode, KeyModifiers),
    Suggestion(usize),
    Field(usize),
    Toast(usize),
    ScrollList,
    ScrollLog,
    ScrollDoctor,
    ScrollRemovals,
    ScrollSettings,
    ScrollDiff,
    ScrollDiffList,
    /// An entry of the diff view's file list.
    DiffEntry(usize),
    /// A remove-dialog row: focus it and toggle it.
    RemoveRow(RemoveItem),
    /// A rename-dialog row or button: focus it, toggle or press it.
    RenameRow(RenameItem),
    /// A close-dialog row or button: focus it, toggle or press it.
    CloseRow(CloseItem),
    /// A settings row: focus it.
    SettingsRow(SettingsAction),
    /// A "save to" choice in settings.
    SettingsLayer(Layer),
    /// A found repo in the add-repo dialog.
    Candidate(usize),
    /// Swallows clicks (a modal's body over the click-to-close backdrop).
    Inert,
    /// Outside an open modal: a click closes it, hover shows nothing.
    Dismiss,
    /// A split's divider; drags resize this pane.
    Divider(crate::panes::SplitId, usize),
}

/// The mouse pointer shape (OSC 22).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Pointer {
    #[default]
    Default,
    Hand,
    ColResize,
    RowResize,
}

impl Pointer {
    pub fn name(self) -> &'static str {
        match self {
            Pointer::Default => "default",
            Pointer::Hand => "pointer",
            Pointer::ColResize => "col-resize",
            Pointer::RowResize => "row-resize",
        }
    }
}

impl Hit {
    /// Something a click does: hover shows it.
    pub fn clickable(&self) -> bool {
        !matches!(
            self,
            Hit::ScrollList
                | Hit::ScrollLog
                | Hit::ScrollDoctor
                | Hit::ScrollRemovals
                | Hit::ScrollSettings
                | Hit::ScrollDiff
                | Hit::ScrollDiffList
                | Hit::Inert
                | Hit::Dismiss
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn smooth_converges() {
        let mut s = Smooth::default();
        s.set(20);
        let mut frames = 0;
        while s.tick() {
            frames += 1;
            assert!(frames < 30);
        }
        assert_eq!(s.offset(), 20);
        assert!(frames > 2, "should ease, not jump");
    }

    #[test]
    fn smooth_follow() {
        let mut s = Smooth::default();
        s.follow(15, 10, 30);
        assert_eq!(s.target(), 6);
        s.follow(2, 10, 30);
        assert_eq!(s.target(), 2);
        s.follow(29, 10, 30);
        assert_eq!(s.target(), 20);
    }

    #[test]
    fn input_editing() {
        let mut i = Input::new("feat/x");
        i.insert('y');
        assert_eq!(i.text, "feat/xy");
        i.delete_word();
        assert_eq!(i.text, "feat/");
        i.delete_word();
        assert_eq!(i.text, "feat");
        i.home();
        i.delete();
        assert_eq!(i.text, "eat");
        i.end();
        i.backspace();
        assert_eq!(i.text, "ea");
    }
}
