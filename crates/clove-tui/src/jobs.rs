//! Jobs: operations running on background threads, the progress they
//! report, and what finishing one does. Each kind of result is handled next
//! to the view it belongs to; this module dispatches.

use crate::app::{App, Effect, Exit};
use crate::fmt::{self, plural};
use crate::model::*;
use clove_core::{Event, GoldenMeta};
use std::path::PathBuf;

/// What a finished job leaves besides its summary: toasts (an open progress
/// view already shows the good news) and effects.
#[derive(Debug, Default)]
pub struct Finish {
    pub toasts: Vec<(ToastKind, String)>,
    pub effects: Vec<Effect>,
    /// A toast offering to undo a removal: what it says and what it restores.
    pub undo: Option<(String, Undo)>,
}

impl Finish {
    pub fn toast(&mut self, kind: ToastKind, text: impl Into<String>) {
        self.toasts.push((kind, text.into()));
    }

    /// Toasts `s` as good news and returns it as the job's summary.
    pub fn ok(&mut self, s: String) -> String {
        self.toast(ToastKind::Ok, s.clone());
        s
    }
}

impl App {
    pub fn spawn(&mut self, task: Task, after: After) -> Vec<Effect> {
        let Some(repo) = self.repo().cloned() else {
            if task.global() {
                return self.spawn_at(None, String::new(), task, after);
            }
            self.toast(ToastKind::Err, "no repository");
            return vec![];
        };
        self.spawn_at(Some(repo.root), repo.name, task, after)
    }

    pub(crate) fn spawn_at(
        &mut self,
        root: Option<PathBuf>,
        repo_name: String,
        task: Task,
        after: After,
    ) -> Vec<Effect> {
        let id = self.next_id;
        self.next_id += 1;
        let job = Job {
            id,
            task,
            after,
            repo: root.clone().unwrap_or_default(),
            repo_name,
            started_ms: self.now_ms,
            ended_ms: None,
            steps: vec![],
            log: vec![],
            log_dropped: 0,
            result: None,
            path: None,
            scroll: Smooth::default(),
            follow: true,
        };
        if job.has_progress() && !matches!(self.modal, Some(Modal::Remove(_))) {
            self.modal = Some(Modal::Job(id));
        }
        self.jobs.push(job);
        // Keep finished history bounded.
        while self.jobs.len() > 30 {
            match self.jobs.iter().position(|j| !j.running()) {
                Some(i) => {
                    self.jobs.remove(i);
                }
                None => break,
            }
        }
        vec![Effect::Spawn { id, root }]
    }

    pub(crate) fn on_event(&mut self, id: u64, ev: Event) {
        let now = self.now_ms;
        let Some(job) = self.job_mut(id) else { return };
        let mut toast = None;
        match ev {
            Event::Start { step } => job.steps.push(StepRow {
                name: step,
                state: StepState::Running { since_ms: now },
            }),
            Event::Done { step, took } => {
                let ms = took.as_secs_f64() * 1000.0;
                match job
                    .steps
                    .iter_mut()
                    .rev()
                    .find(|s| s.name == step && matches!(s.state, StepState::Running { .. }))
                {
                    Some(s) => s.state = StepState::Done { ms },
                    None => job.steps.push(StepRow {
                        name: step,
                        state: StepState::Done { ms },
                    }),
                }
            }
            Event::Skip { step, reason } => job.steps.push(StepRow {
                name: step,
                state: StepState::Skipped { reason },
            }),
            Event::Output { step, line } => job.push_log(LogLine {
                step: Some(step),
                text: fmt::clean_line(&line),
                kind: LogKind::Out,
            }),
            Event::Info { message } => job.push_log(LogLine {
                step: None,
                text: fmt::clean_line(&message),
                kind: LogKind::Info,
            }),
            Event::Warn { message } => {
                for s in job.steps.iter_mut() {
                    if matches!(s.state, StepState::Running { .. })
                        && message.starts_with(&format!("{} failed", s.name))
                    {
                        s.state = StepState::Failed;
                    }
                }
                for l in message.lines() {
                    job.push_log(LogLine {
                        step: None,
                        text: fmt::clean_line(l),
                        kind: LogKind::Warn,
                    });
                }
                if !job.has_progress() {
                    toast = Some(message.lines().next().unwrap_or("").to_string());
                }
            }
        }
        if let Some(t) = toast {
            self.toast(ToastKind::Warn, t);
        }
    }

    pub(crate) fn on_done(&mut self, id: u64, res: Result<Outcome, TaskError>) -> Vec<Effect> {
        let now = self.now_ms;
        let Some(job) = self.job_mut(id) else {
            return vec![];
        };
        job.ended_ms = Some(now);
        let failed = res.is_err();
        for s in &mut job.steps {
            if let StepState::Running { since_ms } = s.state {
                s.state = if failed {
                    StepState::Failed
                } else {
                    StepState::Done {
                        ms: now.saturating_sub(since_ms) as f64,
                    }
                };
            }
        }
        let (repo, task) = (job.repo.clone(), job.task.clone());
        let mut fin = Finish::default();
        let summary = match res {
            Err(e) => Err(self.failed(id, &task, e, &mut fin)),
            Ok(o) => Ok(self.finished(id, &task, o, &mut fin)),
        };
        if let Some(job) = self.job_mut(id) {
            job.result = Some(summary);
        }
        // The open progress view already shows how it went.
        let watching = matches!(self.modal, Some(Modal::Job(j)) if j == id);
        for (k, t) in fin.toasts {
            if !(watching && k == ToastKind::Ok) {
                self.toast(k, t);
            }
        }
        if let Some((text, undo)) = fin.undo {
            self.toast_undo(text, undo);
        }
        if self.repo().is_some_and(|r| r.root == repo) && !task.global() {
            fin.effects.push(Effect::Load);
        }
        fin.effects
    }

    /// Records a failure in the job's log; returns its first line.
    fn failed(&mut self, id: u64, task: &Task, e: TaskError, fin: &mut Finish) -> String {
        if let Some(job) = self.job_mut(id) {
            for l in e.message.lines() {
                job.push_log(LogLine {
                    step: None,
                    text: fmt::clean_line(l),
                    kind: LogKind::Warn,
                });
            }
        }
        let first = e.message.lines().next().unwrap_or("failed").to_string();
        match task {
            Task::Gc { .. } => self.cleanup_failed(&first),
            Task::RemoveBranches { .. } => self.branch_removal_failed(),
            Task::DeinitPlan => self.deinit_plan_failed(&first),
            Task::Doctor => self.doctor_failed(&first),
            _ => {}
        }
        if !self.rewind_refused(task, &e) && !self.update_refused(task, &e) {
            fin.toast(ToastKind::Err, format!("{}: {first}", job_title(task)));
        }
        first
    }

    /// Hands a result to the view it belongs to; returns the job's summary.
    fn finished(&mut self, id: u64, task: &Task, o: Outcome, fin: &mut Finish) -> String {
        match o {
            Outcome::Golden(m) => self.golden_built(id, m, fin),
            Outcome::Clone(info) => self.cloned(id, info, fin),
            Outcome::Forked(info) => self.forked(id, info, fin),
            Outcome::Removed => self.removed(id, fin),
            Outcome::RemovedWhenFree(users) => self.removed_when_free(id, users, fin),
            Outcome::Renamed(d) => self.renamed(*d, fin),
            Outcome::Closed(d) => self.closed(*d, fin),
            Outcome::Stopped(st) => self.stopped(st, fin),
            Outcome::Checkpointed(cp) => checkpointed(cp, fin),
            Outcome::Rewound(rw) => crate::modals::rewind::rewound(rw, fin),
            Outcome::Mounted(p) => self.mounted(id, p, fin),
            Outcome::Unmounted => self.unmounted(id, fin),
            Outcome::Updated(u) => self.updated(id, u, fin),
            Outcome::Gc(c) => self.cleaned(matches!(task, Task::Gc { apply: true }), c, fin),
            Outcome::BranchesRemoved(r) => self.branches_removed(r, fin),
            Outcome::Doctor(checks) => self.doctor_done(checks),
            Outcome::ShellInstalled(path, changed) => {
                crate::modals::settings::shell_installed(path, changed, fin)
            }
            Outcome::Service(on) => self.service_done(on, fin),
            Outcome::Agents {
                state,
                install,
                opencode_skipped,
                skipped_foreign,
                skipped_links,
            } => self.agents_done(
                state,
                install,
                opencode_skipped,
                (skipped_foreign, skipped_links),
                fin,
            ),
            Outcome::Upgraded(u) => self.upgraded(u, fin),
            Outcome::Restored(d) => crate::modals::trash::restored(*d, fin),
            Outcome::Purged(items) => crate::modals::trash::purged(items, fin),
            Outcome::DeinitPlan(p) => self.deinit_planned(*p),
            Outcome::Deinited(d) => self.deinited(d, fin),
            Outcome::FeedbackSent => self.feedback_sent(fin),
        }
    }

    fn golden_built(&mut self, id: u64, m: GoldenMeta, fin: &mut Finish) -> String {
        let elapsed = self.job(id).map_or(0, |j| j.elapsed_ms(self.now_ms));
        let s = fin.ok(format!(
            "golden gen {} at {} in {}",
            m.generation,
            fmt::short_commit(&m.commit),
            fmt::secs(elapsed as f64)
        ));
        if m.dirty {
            fin.toast(
                ToastKind::Warn,
                "warm steps modified tracked files; clones will start dirty",
            );
        }
        if !m.failed_steps.is_empty() {
            fin.toast(
                ToastKind::Warn,
                format!("built without {}: their warm failed", m.failed_steps.join(", ")),
            );
        }
        s
    }

    fn mounted(&mut self, id: u64, path: PathBuf, fin: &mut Finish) -> String {
        let Some(job) = self.job(id) else {
            return String::new();
        };
        let name = job.target().unwrap_or("").to_string();
        match job.after {
            After::Cd => self.exit = Some(Exit::Cd(path)),
            After::Open => fin.effects.push(Effect::OpenEditor(path)),
            After::Nothing => fin.toast(ToastKind::Ok, format!("mounted {name}")),
        }
        format!("mounted {name}")
    }

    fn unmounted(&mut self, id: u64, fin: &mut Finish) -> String {
        let name = self.job(id).and_then(|j| j.target()).unwrap_or("");
        fin.ok(format!("unmounted {name}"))
    }

    fn updated(&mut self, id: u64, u: Option<clove_core::update::Update>, fin: &mut Finish) -> String {
        use clove_core::update::Update;
        let name = self.job(id).and_then(|j| j.target()).unwrap_or("").to_string();
        let (kind, s) = match u {
            None => (
                ToastKind::Ok,
                format!("{name}: back where it was before the update"),
            ),
            Some(Update::UpToDate { base }) => (ToastKind::Info, format!("{name} is up to date with {base}")),
            Some(Update::Updated {
                base,
                commits,
                hint,
                failed_steps,
                ..
            }) => {
                let mut s = format!("{name} is on {base}");
                if let Some(n) = commits {
                    s.push_str(&format!(" ({n} new commit{})", plural(n)));
                }
                if !failed_steps.is_empty() {
                    s.push_str(&format!("; setup failed: {}", failed_steps.join(", ")));
                }
                if let Some(h) = hint {
                    s.push_str(&format!("; {h}"));
                }
                let kind = if failed_steps.is_empty() {
                    ToastKind::Ok
                } else {
                    ToastKind::Warn
                };
                (kind, s)
            }
            Some(Update::Conflict { strategy, files, .. }) => {
                (ToastKind::Warn, self.conflicted(&name, strategy, files))
            }
        };
        fin.toast(kind, s.clone());
        s
    }

    fn upgraded(&mut self, u: clove_core::upgrade::Upgraded, fin: &mut Finish) -> String {
        let s = match u.to {
            Some(to) if clove_core::upgrade::newer(&to, &u.from) => {
                let s = format!("clove {} → {to}: quit and reopen the TUI to use it", u.from);
                self.upgraded_to = Some(to);
                s
            }
            Some(to) => format!("clove {to}: no newer CLI in the tap"),
            None => "upgraded".into(),
        };
        if let Some(v) = &u.app_pending {
            fin.toast(
                ToastKind::Warn,
                format!(
                    "the app's v{v} isn't in the tap yet (the release is still publishing it): update it later"
                ),
            );
        }
        fin.ok(s)
    }
}

fn checkpointed(cp: clove_core::CheckpointInfo, fin: &mut Finish) -> String {
    fin.ok(format!(
        "checkpoint {} of {} in {}",
        cp.meta.id,
        cp.meta.clone,
        fmt::secs(cp.meta.took_ms)
    ))
}

fn job_title(t: &Task) -> String {
    match t {
        Task::Init => "init".into(),
        Task::MoveLiveIn => "move clones".into(),
        Task::Refresh => "refresh".into(),
        Task::New(_) => "new".into(),
        Task::Remove { name, .. } | Task::RemoveTree { name, .. } => format!("remove {name}"),
        Task::ForceRemove { name } => format!("force remove {name}"),
        Task::Checkpoint { name } => format!("checkpoint {name}"),
        Task::Rewind { name, .. } => format!("rewind {name}"),
        Task::Fork { from, .. } => format!("fork {from}"),
        Task::Rename { name, .. } => format!("rename {name}"),
        Task::Close { name, .. } => format!("close {name}"),
        Task::StopProcs { name, .. } => format!("stop processes in {name}"),
        Task::RemoveWorktree { name, .. } => format!("remove worktree {name}"),
        Task::Adopt { name, .. } => format!("adopt {name}"),
        Task::Mount { name } => format!("mount {name}"),
        Task::Unmount { name } => format!("unmount {name}"),
        Task::Gc { .. } => "gc".into(),
        Task::RemoveBranches { .. } => "delete branches".into(),
        Task::DeinitPlan | Task::Deinit { .. } => "deinit".into(),
        Task::Restore { query } => format!("restore {query}"),
        Task::PurgeTrash { .. } => "trash".into(),
        Task::Doctor => "doctor".into(),
        Task::Service { .. } => "service".into(),
        Task::Agents { .. } => "agents".into(),
        Task::Update { name, .. } => format!("update {name}"),
        Task::ShellInstall => "shell integration".into(),
        Task::Upgrade => "upgrade".into(),
        Task::Feedback(_) => "send feedback".into(),
    }
}
