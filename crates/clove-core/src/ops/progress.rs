//! A golden build's steps as it runs, for any process to show: the holder of
//! `refresh.lock` keeps `refresh-progress.json` (every planned step and its
//! state) and `refresh-last.log` (the lines a terminal would print, step
//! output included) in the repo's state folder.

use crate::events::Event;
use crate::util::{human_ms, now_unix, write_atomic};
use serde::{Deserialize, Serialize};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub(crate) const PROGRESS_FILE: &str = "refresh-progress.json";
pub(crate) const LOG_FILE: &str = "refresh-last.log";
/// How a warm step skipped for unchanged inputs reads; the gen follows.
pub(crate) const UNCHANGED_SINCE: &str = "unchanged since gen ";

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum StepState {
    Pending,
    Running,
    Done,
    /// A warm step whose inputs didn't change: the image keeps its output.
    Unchanged,
    Skipped,
    Failed,
    Cancelled,
}

/// One step of a golden build.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RefreshStep {
    pub name: String,
    pub state: StepState,
    /// Unix time it started (running, and after).
    #[serde(default)]
    pub started_at: Option<u64>,
    /// How long it took (done, failed, cancelled).
    #[serde(default)]
    pub ms: Option<f64>,
    /// Unchanged: the generation whose output it keeps.
    #[serde(default)]
    pub since_gen: Option<u32>,
    /// Skipped or failed: why, in one line.
    #[serde(default)]
    pub detail: Option<String>,
}

impl RefreshStep {
    fn pending(name: &str) -> Self {
        Self {
            name: name.to_string(),
            state: StepState::Pending,
            started_at: None,
            ms: None,
            since_gen: None,
            detail: None,
        }
    }

    pub fn finished(&self) -> bool {
        !matches!(self.state, StepState::Pending | StepState::Running)
    }
}

/// How a build ended.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Done,
    Failed,
    Cancelled,
}

/// What `refresh-progress.json` holds: the build that holds the lock now,
/// or the last one once `outcome` is set.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RefreshRun {
    pub pid: u32,
    pub since: u64,
    pub steps: Vec<RefreshStep>,
    #[serde(default)]
    pub outcome: Option<Outcome>,
    #[serde(default)]
    pub ended_at: Option<u64>,
    /// The error it ended with.
    #[serde(default)]
    pub error: Option<String>,
}

impl RefreshRun {
    fn find(&mut self, name: &str, states: &[StepState]) -> Option<&mut RefreshStep> {
        self.steps
            .iter_mut()
            .find(|s| s.name == name && states.contains(&s.state))
    }

    /// The step `name` still to come; an unplanned one goes before the
    /// first pending step.
    fn upcoming(&mut self, name: &str) -> &mut RefreshStep {
        let i = match self
            .steps
            .iter()
            .position(|s| s.name == name && s.state == StepState::Pending)
        {
            Some(i) => i,
            None => {
                let at = self
                    .steps
                    .iter()
                    .position(|s| s.state == StepState::Pending)
                    .unwrap_or(self.steps.len());
                self.steps.insert(at, RefreshStep::pending(name));
                at
            }
        };
        &mut self.steps[i]
    }

    /// Applies one event; true when the record changed.
    pub(crate) fn apply(&mut self, event: &Event, now: u64) -> bool {
        match event {
            Event::Start { step } => {
                let s = self.upcoming(step);
                s.state = StepState::Running;
                s.started_at = Some(now);
            }
            Event::Done { step, took } => {
                let ms = (took.as_secs_f64() * 1000.0).round();
                match self.find(step, &[StepState::Running]) {
                    Some(s) => {
                        s.state = StepState::Done;
                        s.ms = Some(ms);
                    }
                    None => {
                        let s = self.upcoming(step);
                        s.state = StepState::Done;
                        s.ms = Some(ms);
                    }
                }
            }
            Event::Skip { step, reason } => {
                let s = self.upcoming(step);
                match reason.strip_prefix(UNCHANGED_SINCE).and_then(|g| g.parse().ok()) {
                    Some(g) => {
                        s.state = StepState::Unchanged;
                        s.since_gen = Some(g);
                    }
                    None => {
                        s.state = StepState::Skipped;
                        s.detail = Some(reason.clone());
                    }
                }
            }
            Event::Warn { message } => {
                // A best-effort step that failed: its error starts with its label.
                let Some(s) = self.steps.iter_mut().find(|s| {
                    s.state == StepState::Running && message.starts_with(&format!("{} failed", s.name))
                }) else {
                    return false;
                };
                s.state = StepState::Failed;
                s.ms = s.started_at.map(|t| now.saturating_sub(t) as f64 * 1000.0);
                s.detail = message.lines().next().map(str::to_string);
            }
            Event::Output { .. } | Event::Info { .. } => return false,
        }
        true
    }

    /// Ends the record: steps still running stop as failed or cancelled; on
    /// success, planned steps that never ran drop out.
    pub(crate) fn end(&mut self, outcome: Outcome, error: Option<String>, now: u64) {
        let stopped = if outcome == Outcome::Cancelled {
            StepState::Cancelled
        } else {
            StepState::Failed
        };
        for s in &mut self.steps {
            if s.state == StepState::Running {
                s.state = stopped;
                s.ms = s.started_at.map(|t| now.saturating_sub(t) as f64 * 1000.0);
            }
        }
        if outcome == Outcome::Done {
            self.steps.retain(|s| s.state != StepState::Pending);
        }
        self.outcome = Some(outcome);
        self.ended_at = Some(now);
        self.error = error;
    }
}

/// "  ✓ warm deps                 2m11s": the lines `clove refresh` prints
/// when piped, as the service log gets them.
pub(crate) fn log_line(event: &Event) -> Option<String> {
    const W: usize = 24;
    Some(match event {
        Event::Start { .. } => return None,
        Event::Done { step, took } => {
            format!("  ✓ {step:<W$} {:>6}", human_ms(took.as_secs_f64() * 1000.0))
        }
        Event::Skip { step, reason } => format!("  · {step:<W$} {reason}"),
        Event::Output { line, .. } => format!("    │ {line}"),
        Event::Info { message } => format!("  · {message}"),
        Event::Warn { message } => {
            let mut lines = message.lines();
            let mut out = format!("  ! {}", lines.next().unwrap_or(""));
            for l in lines {
                out.push_str(&format!("\n    {l}"));
            }
            out
        }
    })
}

/// Kept by the lock holder: the record, written whole on each step change,
/// and the log, appended as lines come.
pub(crate) struct Tracker {
    path: PathBuf,
    run: Mutex<RefreshRun>,
    log: Mutex<Option<std::fs::File>>,
}

impl Tracker {
    pub(crate) fn start(state: &Path, pid: u32, since: u64, header: &str) -> Self {
        let log = std::fs::File::create(state.join(LOG_FILE)).ok();
        let t = Self {
            path: state.join(PROGRESS_FILE),
            run: Mutex::new(RefreshRun {
                pid,
                since,
                steps: vec![],
                outcome: None,
                ended_at: None,
                error: None,
            }),
            log: Mutex::new(log),
        };
        t.write_log(header);
        t.save(&t.run.lock().unwrap());
        t
    }

    fn save(&self, run: &RefreshRun) {
        if let Ok(b) = serde_json::to_vec(run) {
            let _ = write_atomic(&self.path, &b);
        }
    }

    pub(crate) fn write_log(&self, line: &str) {
        if let Some(f) = self.log.lock().unwrap().as_mut() {
            let _ = writeln!(f, "{line}");
        }
    }

    /// The steps the build will run, in order, before it runs them.
    pub(crate) fn plan(&self, steps: &[String]) {
        let mut run = self.run.lock().unwrap();
        for name in steps {
            run.steps.push(RefreshStep::pending(name));
        }
        self.save(&run);
    }

    pub(crate) fn event(&self, event: &Event) {
        if let Some(line) = log_line(event) {
            self.write_log(&line);
        }
        let mut run = self.run.lock().unwrap();
        if run.outcome.is_none() && run.apply(event, now_unix()) {
            self.save(&run);
        }
    }

    /// Ends the record once; later calls change nothing.
    pub(crate) fn end(&self, outcome: Outcome, error: Option<String>, summary: &str) {
        let mut run = self.run.lock().unwrap();
        if run.outcome.is_some() {
            return;
        }
        run.end(outcome, error, now_unix());
        self.save(&run);
        drop(run);
        self.write_log(summary);
    }
}

/// The record in `state`, as the last build left it or the running one keeps it.
pub(crate) fn read_run(state: &Path) -> Option<RefreshRun> {
    crate::repo::read_json(&state.join(PROGRESS_FILE)).ok().flatten()
}

/// The last `n` lines of the build log, reading at most its last 256 KiB.
pub(crate) fn tail_log(state: &Path, n: usize) -> Vec<String> {
    const MAX: u64 = 256 * 1024;
    let Ok(mut f) = std::fs::File::open(state.join(LOG_FILE)) else {
        return vec![];
    };
    let len = f.metadata().map(|m| m.len()).unwrap_or(0);
    let from = len.saturating_sub(MAX);
    if f.seek(SeekFrom::Start(from)).is_err() {
        return vec![];
    }
    let mut buf = vec![];
    if f.read_to_end(&mut buf).is_err() {
        return vec![];
    }
    let text = String::from_utf8_lossy(&buf);
    let mut lines: Vec<&str> = text.lines().collect();
    // Cut mid-line: drop the partial first one.
    if from > 0 && !lines.is_empty() {
        lines.remove(0);
    }
    let skip = lines.len().saturating_sub(n);
    lines[skip..].iter().map(|l| l.to_string()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn run(steps: &[&str]) -> RefreshRun {
        RefreshRun {
            pid: 1,
            since: 100,
            steps: steps.iter().map(|s| RefreshStep::pending(s)).collect(),
            outcome: None,
            ended_at: None,
            error: None,
        }
    }

    fn states(r: &RefreshRun) -> Vec<(&str, StepState)> {
        r.steps.iter().map(|s| (s.name.as_str(), s.state)).collect()
    }

    fn start(step: &str) -> Event {
        Event::Start { step: step.into() }
    }

    fn done(step: &str, ms: u64) -> Event {
        Event::Done {
            step: step.into(),
            took: Duration::from_millis(ms),
        }
    }

    #[test]
    fn steps_go_from_pending_to_running_to_done() {
        let mut r = run(&["clone golden", "warm deps", "index"]);
        assert!(r.apply(&start("clone golden"), 100));
        assert_eq!(r.steps[0].state, StepState::Running);
        assert_eq!(r.steps[0].started_at, Some(100));
        r.apply(&done("clone golden", 1234), 101);
        r.apply(&start("warm deps"), 101);
        assert_eq!(
            states(&r),
            [
                ("clone golden", StepState::Done),
                ("warm deps", StepState::Running),
                ("index", StepState::Pending)
            ]
        );
        assert_eq!(r.steps[0].ms, Some(1234.0));
        assert!(!r.apply(
            &Event::Output {
                step: "warm deps".into(),
                line: "x".into()
            },
            102
        ));
    }

    #[test]
    fn unchanged_and_skipped_steps_say_why() {
        let mut r = run(&["fetch", "warm deps", "warm gen"]);
        r.apply(
            &Event::Skip {
                step: "fetch".into(),
                reason: "fetched 2m ago (--fetch to force)".into(),
            },
            100,
        );
        r.apply(
            &Event::Skip {
                step: "warm deps".into(),
                reason: format!("{UNCHANGED_SINCE}41"),
            },
            100,
        );
        assert_eq!(r.steps[0].state, StepState::Skipped);
        assert_eq!(
            r.steps[0].detail.as_deref(),
            Some("fetched 2m ago (--fetch to force)")
        );
        assert_eq!(r.steps[1].state, StepState::Unchanged);
        assert_eq!(r.steps[1].since_gen, Some(41));
        assert_eq!(r.steps[2].state, StepState::Pending);
    }

    #[test]
    fn unplanned_steps_go_before_the_pending_ones() {
        let mut r = run(&["mount", "index"]);
        r.apply(&start("mount"), 100);
        r.apply(&done("mount", 5), 100);
        r.apply(&start("copy files"), 100);
        assert_eq!(
            states(&r),
            [
                ("mount", StepState::Done),
                ("copy files", StepState::Running),
                ("index", StepState::Pending)
            ]
        );
    }

    #[test]
    fn a_failed_best_effort_step_is_marked_and_the_build_goes_on() {
        let mut r = run(&["warm a", "warm b"]);
        r.apply(&start("warm a"), 100);
        r.apply(
            &Event::Warn {
                message: "warm a failed (exit status: 1): pnpm i\nboom\nb is a detected nested project"
                    .into(),
            },
            103,
        );
        assert_eq!(r.steps[0].state, StepState::Failed);
        assert_eq!(r.steps[0].ms, Some(3000.0));
        assert_eq!(
            r.steps[0].detail.as_deref(),
            Some("warm a failed (exit status: 1): pnpm i")
        );
        // Other warnings leave the steps alone.
        assert!(!r.apply(
            &Event::Warn {
                message: "dirty".into()
            },
            103
        ));
    }

    #[test]
    fn ending_stops_the_running_step() {
        let mut r = run(&["warm deps", "index", "unmount"]);
        r.apply(&start("warm deps"), 100);
        r.end(Outcome::Cancelled, Some("cancelled".into()), 110);
        assert_eq!(r.steps[0].state, StepState::Cancelled);
        assert_eq!(r.steps[0].ms, Some(10_000.0));
        assert_eq!(
            r.steps[1].state,
            StepState::Pending,
            "what never ran stays to see"
        );
        assert_eq!(r.outcome, Some(Outcome::Cancelled));

        let mut r = run(&["warm deps", "index"]);
        r.apply(&start("warm deps"), 100);
        r.end(Outcome::Failed, Some("boom".into()), 101);
        assert_eq!(r.steps[0].state, StepState::Failed);

        let mut r = run(&["fetch", "index"]);
        r.apply(&start("index"), 100);
        r.apply(&done("index", 1), 100);
        r.end(Outcome::Done, None, 101);
        assert_eq!(
            states(&r),
            [("index", StepState::Done)],
            "planned steps that never ran drop out"
        );
    }

    #[test]
    fn the_tracker_writes_the_record_and_the_log() {
        let dir = tempfile::tempdir().unwrap();
        let t = Tracker::start(dir.path(), 42, 100, "refresh app");
        t.plan(&["warm deps".into(), "index".into()]);
        t.event(&start("warm deps"));
        t.event(&Event::Output {
            step: "warm deps".into(),
            line: "installing".into(),
        });
        let r = read_run(dir.path()).unwrap();
        assert_eq!((r.pid, r.since), (42, 100));
        assert_eq!(r.steps[0].state, StepState::Running);
        t.event(&done("warm deps", 2500));
        t.end(Outcome::Done, None, "● golden gen 2");
        t.end(Outcome::Failed, None, "ignored");
        let r = read_run(dir.path()).unwrap();
        assert_eq!(r.outcome, Some(Outcome::Done));
        assert_eq!(states(&r), [("warm deps", StepState::Done)]);
        let log = tail_log(dir.path(), 10);
        assert_eq!(log[0], "refresh app");
        assert_eq!(log[1], "    │ installing");
        assert!(
            log[2].starts_with("  ✓ warm deps") && log[2].ends_with("2.5s"),
            "{log:?}"
        );
        assert_eq!(log.last().map(String::as_str), Some("● golden gen 2"));
        assert_eq!(tail_log(dir.path(), 1), ["● golden gen 2"]);
    }
}
