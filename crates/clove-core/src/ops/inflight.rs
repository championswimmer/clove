//! A golden image build in progress, as other processes see it: who holds
//! `refresh.lock` and which step it is on, waiting for it, and asking it to
//! stop. The holder writes its step into the lock file itself, so a record
//! can't outlive the build: it only counts while the lock is held.

use super::progress::{Outcome, RefreshRun, RefreshStep, StepState, Tracker, read_run, tail_log};
use crate::error::Refusal;
use crate::events::{Event, Reporter};
use crate::git;
use crate::repo::{Clove, read_json, write_json};
use crate::util::{FileLock, LockHolder, human_age, human_ms, now_unix};
use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicI32, Ordering};
use std::time::Duration;

pub(crate) const REFRESH_LOCK: &str = "refresh.lock";
/// Holds the pid of the build asked to stop.
const CANCEL_FILE: &str = "refresh.cancel";
/// The last build stopped on request, so auto refresh doesn't start it again.
pub(crate) const CANCELLED_FILE: &str = "refresh.cancelled";
/// The step a build shows while it waits for another one.
pub const WAIT_STEP: &str = "wait for other refresh";
/// How the wait reads: `clove refresh` prints it on stderr.
pub const REFRESH_WAIT: &str = "waiting for the other refresh to finish: ";

/// A golden image build some process is running now.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RefreshProgress {
    /// 0 when the holder didn't say (a clove from before this record).
    pub pid: u32,
    /// Its command, like `clove refresh --all-repos --if-stale`.
    pub command: String,
    /// Unix time it took the lock.
    pub since: Option<u64>,
    pub step: Option<String>,
    pub step_since: Option<u64>,
    /// Asked to stop and not stopped yet.
    pub cancelling: bool,
    /// Every step it plans, in order, and how far each got. Empty from a
    /// clove that didn't record them.
    #[serde(default)]
    pub steps: Vec<RefreshStep>,
}

impl RefreshProgress {
    fn parse(s: &str) -> Self {
        let mut p = match LockHolder::parse(s) {
            Some(h) => Self {
                pid: h.pid,
                command: h.what,
                since: Some(h.since),
                step: None,
                step_since: None,
                cancelling: false,
                steps: vec![],
            },
            // Older cloves wrote their pid alone.
            None => Self {
                pid: s.trim().parse().unwrap_or(0),
                command: String::new(),
                since: None,
                step: None,
                step_since: None,
                cancelling: false,
                steps: vec![],
            },
        };
        if let Some((at, step)) = s.lines().nth(1).and_then(|l| l.split_once(' '))
            && let Ok(at) = at.parse()
        {
            p.step = Some(step.trim().to_string());
            p.step_since = Some(at);
        }
        p
    }

    /// "`clove refresh --all-repos` (pid 12) is on warm deps (1m)".
    pub fn describe(&self) -> String {
        let who = match (self.command.is_empty(), self.pid) {
            (true, 0) => "another clove process".to_string(),
            (true, pid) => format!("clove (pid {pid})"),
            (false, pid) => format!("`{}` (pid {pid})", self.command),
        };
        let now = now_unix();
        match (&self.step, self.step_since, self.since) {
            (Some(step), Some(at), _) => {
                format!("{who} is on {step} ({})", human_age(now.saturating_sub(at)))
            }
            (None, _, Some(at)) => format!("{who} started {} ago", human_age(now.saturating_sub(at))),
            _ => format!("{who} is building it"),
        }
    }

    /// Steps run so far (done, unchanged, skipped, failed) and how many there are.
    pub fn counts(&self) -> (usize, usize) {
        let ended = self.steps.iter().filter(|s| s.finished()).count();
        (ended, self.steps.len())
    }

    /// The step running now, 1-based, out of how many: "step 12 of 31".
    pub fn position(&self) -> Option<(usize, usize)> {
        if self.steps.is_empty() {
            return None;
        }
        let at = match self.steps.iter().position(|s| s.state == StepState::Running) {
            Some(i) => i + 1,
            None => (self.counts().0 + 1).min(self.steps.len()),
        };
        Some((at, self.steps.len()))
    }
}

/// A build stopped on request, and the base commit it was building.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CancelledRefresh {
    pub at: u64,
    pub base_commit: Option<String>,
}

/// The first line of the lock: who holds it, as [`LockHolder`] reads it.
fn holder_line(since: u64) -> String {
    format!(
        "{} {since} {}\n",
        std::process::id(),
        crate::util::process_label()
    )
}

/// Rewrites the lock's content in place: replacing the file would make a
/// new inode the lock no longer covers.
fn write_lock(path: &Path, content: &str) {
    use std::io::{Seek, Write};
    if let Ok(mut f) = std::fs::OpenOptions::new().write(true).open(path) {
        let _ = f.seek(std::io::SeekFrom::Start(0));
        let _ = f.write_all(content.as_bytes());
        let _ = f.set_len(content.len() as u64);
    }
}

/// Wraps a reporter: each step that starts is written into the lock, and
/// every event into the build's progress record and log.
pub(crate) struct Progress<'a> {
    inner: &'a dyn Reporter,
    path: PathBuf,
    head: String,
    tracker: Arc<Tracker>,
}

impl Reporter for Progress<'_> {
    fn event(&self, event: Event) {
        if let Event::Start { step } = &event {
            write_lock(&self.path, &format!("{}{} {step}\n", self.head, now_unix()));
        }
        self.tracker.event(&event);
        self.inner.event(event);
    }
}

// ---- signals -------------------------------------------------------------

static SIGNAL: AtomicI32 = AtomicI32::new(0);

extern "C" fn on_signal(sig: libc::c_int) {
    // A second one means now.
    if SIGNAL.swap(sig, Ordering::SeqCst) != 0 {
        // SAFETY: _exit is async-signal-safe.
        unsafe { libc::_exit(128 + sig) };
    }
}

/// Turns Ctrl-C, SIGTERM and SIGHUP into a clean stop of a golden build:
/// warm steps run in their own process group, out of the terminal's reach,
/// so clove stops them and drops the half-built generation. A second signal
/// exits at once.
pub fn trap_cancel_signals() {
    for sig in [libc::SIGINT, libc::SIGTERM, libc::SIGHUP] {
        // SAFETY: the handler only touches an atomic and calls _exit.
        unsafe { libc::signal(sig, on_signal as *const () as libc::sighandler_t) };
    }
}

/// A trapped signal arrived.
pub fn signalled() -> bool {
    SIGNAL.load(Ordering::SeqCst) != 0
}

// ---- cancelling ------------------------------------------------------------

/// Whether the running build should stop: a trapped signal, or a cancel
/// request naming this process.
pub(crate) struct Cancel {
    file: PathBuf,
}

impl Cancel {
    pub(crate) fn requested(&self) -> bool {
        signalled() || requested_pid(&self.file) == Some(std::process::id())
    }

    pub(crate) fn check(&self) -> Result<()> {
        if self.requested() {
            return Err(cancelled("cancelled"));
        }
        Ok(())
    }

    /// Stopped by a person (a request, Ctrl-C) rather than by the system
    /// shutting clove down: only then does auto refresh hold off.
    pub(crate) fn by_user(&self) -> bool {
        let sig = SIGNAL.load(Ordering::SeqCst);
        sig == libc::SIGINT || (sig == 0 && requested_pid(&self.file) == Some(std::process::id()))
    }

    /// The check a step polls while its command runs.
    pub(crate) fn as_fn(&self) -> impl Fn() -> bool + '_ {
        || self.requested()
    }
}

fn requested_pid(file: &Path) -> Option<u32> {
    std::fs::read_to_string(file).ok()?.trim().parse().ok()
}

pub(crate) fn cancelled(why: impl Into<String>) -> anyhow::Error {
    Refusal::Cancelled { why: why.into() }.into()
}

pub(crate) fn is_cancelled(e: &anyhow::Error) -> bool {
    matches!(Refusal::of(e), Some(Refusal::Cancelled { .. }))
}

/// The refresh lock, held while building, with the build's progress and
/// its cancel check.
pub(crate) struct Held {
    _lock: FileLock,
    path: PathBuf,
    head: String,
    pub cancel: Cancel,
    /// When it had to wait for another build: since when.
    pub waited_since: Option<u64>,
    tracker: Arc<Tracker>,
}

impl Held {
    pub(crate) fn reporter<'a>(&self, inner: &'a dyn Reporter) -> Progress<'a> {
        Progress {
            inner,
            path: self.path.clone(),
            head: self.head.clone(),
            tracker: self.tracker.clone(),
        }
    }

    /// The steps the build will run, in order.
    pub(crate) fn plan(&self, steps: &[String]) {
        self.tracker.plan(steps);
    }

    pub(crate) fn ended(&self, res: &Result<crate::repo::GoldenMeta>) {
        match res {
            Ok(meta) => self.built(meta),
            Err(e) => self.failed(e),
        }
    }

    fn built(&self, meta: &crate::repo::GoldenMeta) {
        let total: f64 = meta.timings.iter().map(|t| t.ms).sum();
        self.tracker.end(
            Outcome::Done,
            None,
            &format!(
                "● golden gen {} at {} ({})",
                meta.generation,
                meta.commit.get(..10).unwrap_or(&meta.commit),
                human_ms(total)
            ),
        );
    }

    fn failed(&self, e: &anyhow::Error) {
        let (outcome, mark) = if is_cancelled(e) {
            (Outcome::Cancelled, "■")
        } else {
            (Outcome::Failed, "✗")
        };
        self.tracker
            .end(outcome, Some(format!("{e:#}")), &format!("{mark} {e:#}"));
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        self.tracker
            .end(Outcome::Failed, Some("stopped".into()), "✗ stopped");
        // Only ours: a request for the next holder stays.
        if requested_pid(&self.cancel.file) == Some(std::process::id()) {
            let _ = std::fs::remove_file(&self.cancel.file);
        }
    }
}

impl Clove {
    fn refresh_lock_path(&self) -> PathBuf {
        self.state.join(REFRESH_LOCK)
    }

    fn cancel_path(&self) -> PathBuf {
        self.state.join(CANCEL_FILE)
    }

    /// The build running now, by this process or another, if any.
    pub fn refresh_progress(&self) -> Option<RefreshProgress> {
        let path = self.refresh_lock_path();
        if !path.exists() || FileLock::try_acquire_existing(&path).is_ok() {
            return None;
        }
        let mut p = RefreshProgress::parse(&std::fs::read_to_string(&path).unwrap_or_default());
        p.cancelling = p.pid != 0 && requested_pid(&self.cancel_path()) == Some(p.pid);
        if let Some(run) = read_run(&self.state)
            && run.pid == p.pid
            && Some(run.since) == p.since
            && run.outcome.is_none()
        {
            p.steps = run.steps;
        }
        Some(p)
    }

    /// The build running now or, when none runs, the last one, as its
    /// progress record has it.
    pub fn last_refresh(&self) -> Option<RefreshRun> {
        read_run(&self.state)
    }

    /// The last `n` lines of the running (or last) build's log: what
    /// `clove refresh` prints, step output included.
    pub fn refresh_log(&self, n: usize) -> Vec<String> {
        tail_log(&self.state, n)
    }

    /// Pid of the process refreshing the golden image right now, if any.
    pub fn refreshing(&self) -> Option<u32> {
        self.refresh_progress().map(|p| p.pid)
    }

    /// Asks the running build to stop. It kills its step's process group,
    /// drops the half-built generation and lets go of the lock; the current
    /// image keeps serving clones. Returns the build asked, None when none runs.
    pub fn cancel_refresh(&self) -> Result<Option<RefreshProgress>> {
        let Some(mut p) = self.refresh_progress() else {
            return Ok(None);
        };
        if p.pid == 0 {
            anyhow::bail!(
                "the refresh running now doesn't say which process it is; it may be an older clove"
            );
        }
        crate::util::write_atomic(&self.cancel_path(), p.pid.to_string().as_bytes())?;
        p.cancelling = true;
        Ok(Some(p))
    }

    /// Waits up to `limit` for the running build to let go of the lock.
    pub fn wait_refresh_stopped(&self, limit: Duration) -> bool {
        let start = std::time::Instant::now();
        while start.elapsed() < limit {
            if self.refresh_progress().is_none() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(200));
        }
        false
    }

    /// The last build stopped on request, while the base still points
    /// where it did: auto refresh leaves the repo alone until it moves.
    pub fn refresh_cancelled(&self) -> Option<CancelledRefresh> {
        let path = self.state.join(CANCELLED_FILE);
        let c: CancelledRefresh = read_json(&path).ok().flatten()?;
        let now = git::commit_of(&self.root, &self.config.base);
        (now.is_some() && now == c.base_commit).then_some(c)
    }

    pub(crate) fn note_cancelled(&self) {
        let c = CancelledRefresh {
            at: now_unix(),
            base_commit: git::commit_of(&self.root, &self.config.base),
        };
        let _ = write_json(&self.state.join(CANCELLED_FILE), &c);
    }

    pub(crate) fn clear_cancelled(&self) {
        let _ = std::fs::remove_file(self.state.join(CANCELLED_FILE));
    }

    /// Takes the refresh lock. While another build holds it, says who and
    /// what step it is on, and fails if that build gets cancelled: this
    /// one was following it.
    pub(crate) fn hold_refresh(&self, r: &dyn Reporter) -> Result<Held> {
        std::fs::create_dir_all(&self.state)?;
        let path = self.refresh_lock_path();
        let mut waited_since = None;
        // A status read takes the lock for an instant: not worth a wait step.
        let quick = (0..3).find_map(|i| {
            if i > 0 {
                std::thread::sleep(Duration::from_millis(40));
            }
            FileLock::try_acquire(&path).ok()
        });
        let lock = match quick {
            Some(l) => l,
            None => {
                let since = now_unix();
                let start = std::time::Instant::now();
                waited_since = Some(since);
                r.event(Event::Start {
                    step: WAIT_STEP.into(),
                });
                let mut said = String::new();
                let lock = loop {
                    if let Ok(l) = FileLock::try_acquire(&path) {
                        break l;
                    }
                    if signalled() {
                        return Err(cancelled("cancelled while waiting for the other refresh"));
                    }
                    if self.cancelled_since(since) {
                        return Err(cancelled("the refresh this one was waiting for was cancelled"));
                    }
                    if let Some(p) = self.refresh_progress() {
                        let line = p.describe();
                        // The step, not its timer: a new line when it moves on.
                        let key = format!("{:?}{:?}", p.pid, p.step);
                        if said.is_empty() {
                            r.event(Event::Info {
                                message: format!("{REFRESH_WAIT}{line}"),
                            });
                        }
                        if key != said {
                            r.event(Event::Output {
                                step: WAIT_STEP.into(),
                                line,
                            });
                            said = key;
                        }
                    }
                    std::thread::sleep(Duration::from_millis(250));
                };
                r.event(Event::Done {
                    step: WAIT_STEP.into(),
                    took: start.elapsed(),
                });
                if self.cancelled_since(since) {
                    return Err(cancelled("the refresh this one was waiting for was cancelled"));
                }
                lock
            }
        };
        // A leftover request for this pid would stop the build at once.
        if requested_pid(&self.cancel_path()) == Some(std::process::id()) {
            let _ = std::fs::remove_file(self.cancel_path());
        }
        let since = now_unix();
        let head = holder_line(since);
        write_lock(&path, &head);
        let tracker = Arc::new(Tracker::start(
            &self.state,
            std::process::id(),
            since,
            &format!(
                "{}: `{}` (pid {})",
                self.name,
                crate::util::process_label(),
                std::process::id()
            ),
        ));
        Ok(Held {
            _lock: lock,
            path,
            head,
            cancel: Cancel {
                file: self.cancel_path(),
            },
            waited_since,
            tracker,
        })
    }

    fn cancelled_since(&self, since: u64) -> bool {
        read_json::<CancelledRefresh>(&self.state.join(CANCELLED_FILE))
            .ok()
            .flatten()
            .is_some_and(|c| c.at >= since)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_reads_the_holder_and_its_step() {
        let p = RefreshProgress::parse("42 1700000000 clove refresh --all-repos\n1700000060 warm deps\n");
        assert_eq!(p.pid, 42);
        assert_eq!(p.command, "clove refresh --all-repos");
        assert_eq!(p.since, Some(1_700_000_000));
        assert_eq!(p.step.as_deref(), Some("warm deps"));
        assert_eq!(p.step_since, Some(1_700_000_060));
        assert!(
            p.describe()
                .starts_with("`clove refresh --all-repos` (pid 42) is on warm deps (")
        );

        // An older clove wrote its pid alone.
        let old = RefreshProgress::parse("77");
        assert_eq!((old.pid, old.since, old.step.clone()), (77, None, None));
        assert_eq!(old.describe(), "clove (pid 77) is building it");
        assert_eq!(RefreshProgress::parse("").pid, 0);
    }
}
