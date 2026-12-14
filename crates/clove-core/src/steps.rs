//! Runs warm, setup and teardown step commands, streaming their output as events and to a log.

use crate::config::{Exec, Step};
use crate::detect::wrap;
use crate::events::{Event, Reporter};
use anyhow::{Result, bail};
use std::collections::{BTreeMap, VecDeque};
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::Mutex;

pub struct StepRun<'a> {
    pub label: &'a str,
    pub command: &'a str,
    pub cwd: &'a Path,
    pub exec: Exec,
    pub step: &'a Step,
    pub env: &'a BTreeMap<String, String>,
    pub log: &'a Path,
    /// Polled while the command runs; when it turns true the command's whole
    /// process group is stopped. The command then gets its own group, so a
    /// terminal's Ctrl-C reaches clove only, which turns it into this.
    pub cancel: Option<&'a dyn Fn() -> bool>,
}

/// How long a cancelled step gets after SIGTERM before SIGKILL.
const KILL_GRACE: std::time::Duration = std::time::Duration::from_secs(3);

/// Runs one step command. On failure the error carries the last lines of output
/// and the log path.
pub fn run_step(r: &dyn Reporter, run: StepRun<'_>) -> Result<()> {
    let argv = if run.step.wrap {
        wrap(run.exec, run.command)
    } else {
        wrap(Exec::None, run.command)
    };
    if let Some(p) = run.log.parent() {
        std::fs::create_dir_all(p)?;
    }
    let log = Mutex::new(std::fs::File::create(run.log)?);
    writeln!(log.lock().unwrap(), "$ {}", run.command)?;

    let mut cmd = Command::new(&argv[0]);
    for k in crate::identity::CLONE_VARS {
        cmd.env_remove(k);
    }
    if run.cancel.is_some() {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    let mut child = cmd
        .args(&argv[1..])
        .current_dir(run.cwd)
        .envs(run.env)
        .envs(&run.step.env)
        .env("CI", std::env::var("CI").unwrap_or_else(|_| "true".into()))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| anyhow::anyhow!("{}: cannot start {}: {e}", run.label, argv[0]))?;

    let tail = Mutex::new(VecDeque::<String>::new());
    let streams: [Box<dyn std::io::Read + Send>; 2] = [
        Box::new(child.stdout.take().expect("piped")),
        Box::new(child.stderr.take().expect("piped")),
    ];
    let status = std::thread::scope(|s| {
        for stream in streams {
            let (log, tail) = (&log, &tail);
            s.spawn(move || {
                for line in BufReader::new(stream).lines().map_while(Result::ok) {
                    let _ = writeln!(log.lock().unwrap(), "{line}");
                    {
                        let mut t = tail.lock().unwrap();
                        t.push_back(line.clone());
                        if t.len() > 20 {
                            t.pop_front();
                        }
                    }
                    r.event(Event::Output {
                        step: run.label.to_string(),
                        line,
                    });
                }
            });
        }
        wait(&mut child, run.cancel, run.label)
    })?;

    if !status.success() {
        let t = tail.lock().unwrap();
        let last: Vec<_> = t.iter().rev().take(8).rev().cloned().collect();
        bail!(
            "{} failed ({status}): {}\n{}\nfull log: {}",
            run.label,
            run.command,
            last.join("\n"),
            run.log.display()
        );
    }
    Ok(())
}

/// Waits for the step's command, stopping its process group (pnpm and the
/// node processes under it) when `cancel` says so: SIGTERM, then SIGKILL
/// after [`KILL_GRACE`].
fn wait(
    child: &mut std::process::Child,
    cancel: Option<&dyn Fn() -> bool>,
    label: &str,
) -> Result<std::process::ExitStatus> {
    let Some(cancel) = cancel else {
        return Ok(child.wait()?);
    };
    let poll = std::time::Duration::from_millis(200);
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(status);
        }
        if cancel() {
            break;
        }
        std::thread::sleep(poll);
    }
    let pgid = child.id() as i32;
    // SAFETY: the group is the step's own (process_group(0) above).
    unsafe { libc::killpg(pgid, libc::SIGTERM) };
    let start = std::time::Instant::now();
    while start.elapsed() < KILL_GRACE {
        if child.try_wait()?.is_some() && !group_alive(pgid) {
            break;
        }
        std::thread::sleep(poll);
    }
    // Children that outlived their parent, or a parent ignoring SIGTERM.
    unsafe { libc::killpg(pgid, libc::SIGKILL) };
    let _ = child.wait();
    Err(crate::error::Refusal::Cancelled {
        why: format!("{label} cancelled"),
    }
    .into())
}

fn group_alive(pgid: i32) -> bool {
    // SAFETY: signal 0 only checks that the group has members.
    unsafe { libc::killpg(pgid, 0) == 0 }
}
