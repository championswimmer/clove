//! Long operations (init, refresh, new, remove, deinit) run on their own
//! thread and stream clove's progress events to the sink.

use crate::{CmdError, Sink, json};
use clove_core::{Clove, Event, NewOptions, RemoveOptions};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum OpRequest {
    Init {
        root: PathBuf,
    },
    Refresh {
        root: PathBuf,
    },
    New {
        root: PathBuf,
        branch: Option<String>,
        base: Option<String>,
        name: Option<String>,
        #[serde(default)]
        no_setup: bool,
        #[serde(default)]
        detach: bool,
        /// The group to file it under.
        #[serde(default)]
        group: Option<String>,
    },
    Remove {
        root: PathBuf,
        name: String,
        #[serde(default)]
        force: bool,
        #[serde(default)]
        delete_branch: bool,
        #[serde(default)]
        no_teardown: bool,
        /// Something holds it: unmount it anyway, as cleanup would remove it
        /// (the other options are ignored).
        #[serde(default)]
        force_unmount: bool,
    },
    /// `clove close`: close the clone's PR, remove it, delete its branches.
    Close {
        root: PathBuf,
        name: String,
        #[serde(default)]
        force: bool,
        #[serde(default)]
        keep_remote: bool,
        #[serde(default)]
        comment: Option<String>,
    },
    /// `git worktree remove` on a plain worktree, never forced.
    RemoveWorktree {
        root: PathBuf,
        path: PathBuf,
        #[serde(default)]
        delete_branch: bool,
        /// Discard uncommitted changes (`git worktree remove --force`).
        #[serde(default)]
        force: bool,
        /// Lift its `git worktree lock` first.
        #[serde(default)]
        unlock: bool,
    },
    /// Turn a plain worktree into a clone on its branch.
    Adopt {
        root: PathBuf,
        path: PathBuf,
        name: Option<String>,
    },
    Deinit {
        root: PathBuf,
        /// `deinit --all`: remove every clone and empty the trash first.
        #[serde(default)]
        all: bool,
        /// With `all`: even clones with work that would be lost, or in use.
        #[serde(default)]
        force: bool,
    },
    /// Linux: clones drifted from `clone_root` (`live_in`). Removes them and
    /// the golden image, then builds it again where /etc/fstab mounts it.
    MoveLiveIn {
        root: PathBuf,
    },
    /// `clove fork`: a new clone from another's current state. No name: a
    /// generated one (`<from>-a`, on `<from's branch>-a`).
    Fork {
        root: PathBuf,
        from: String,
        #[serde(default)]
        name: Option<String>,
    },
    /// `clove rewind`: back to a checkpoint (None: the newest made by hand).
    Rewind {
        root: PathBuf,
        name: String,
        #[serde(default)]
        id: Option<String>,
        /// Unmount even while processes use the clone.
        #[serde(default)]
        force: bool,
    },
    /// `clove update`: onto the latest base, or finish or undo a stopped one.
    Update {
        root: PathBuf,
        name: String,
        #[serde(default)]
        step: UpdateStep,
        #[serde(default)]
        autostash: bool,
    },
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UpdateStep {
    #[default]
    Run,
    Continue,
    Abort,
}

#[derive(Clone, Serialize)]
struct OpStarted {
    id: String,
    at: u64,
    op: OpRequest,
}

#[derive(Clone, Serialize)]
struct OpEvent {
    id: String,
    /// Milliseconds since the Unix epoch, so the UI can lay steps on a timeline.
    at: u64,
    event: Event,
}

#[derive(Clone, Serialize)]
struct OpFinished {
    id: String,
    at: u64,
    ok: bool,
    error: Option<CmdError>,
    result: serde_json::Value,
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

static NEXT: AtomicU64 = AtomicU64::new(1);

/// Starts an operation and returns its id at once. The sink hears
/// `op-started`, then `op-event` for progress and `op-finished` for the outcome.
pub fn start_op(sink: Arc<dyn Sink>, op: OpRequest) -> anyhow::Result<String> {
    let id = format!("op-{}-{}", now_ms(), NEXT.fetch_add(1, Ordering::Relaxed));
    sink.emit(
        "op-started",
        json(&OpStarted {
            id: id.clone(),
            at: now_ms(),
            op: op.clone(),
        }),
    );
    let thread_id = id.clone();
    std::thread::Builder::new()
        .name(format!("clove-{id}"))
        .spawn(move || {
            let id = thread_id;
            let events = sink.clone();
            let events_id = id.clone();
            let reporter = move |event: Event| {
                events.emit(
                    "op-event",
                    json(&OpEvent {
                        id: events_id.clone(),
                        at: now_ms(),
                        event,
                    }),
                );
            };
            let res = run(&op, &reporter);
            let (ok, error, result) = match res {
                Ok(v) => (true, None, v),
                Err(e) => (false, Some(CmdError::from(e)), serde_json::Value::Null),
            };
            sink.emit(
                "op-finished",
                json(&OpFinished {
                    id,
                    at: now_ms(),
                    ok,
                    error,
                    result,
                }),
            );
        })?;
    Ok(id)
}

/// `{ "trash": id }` for the removed clone's trash entry, which Undo
/// restores; null when the trash is off.
fn trashed(c: &Clove, name: &str) -> serde_json::Value {
    match c
        .last_removal(name)
        .and_then(|e| e.trash)
        .filter(|id| c.in_trash(id))
    {
        Some(id) => serde_json::json!({ "trash": id }),
        None => serde_json::Value::Null,
    }
}

/// The app stays up, so it waits for a busy clone itself; a later clove
/// command picks the removal up if the app quits first.
fn remove_when_free(root: &std::path::Path) {
    let root = root.to_path_buf();
    std::thread::spawn(move || {
        if let Ok(c) = Clove::open(&root) {
            let _ = c.wait_and_remove_pending(std::time::Duration::from_secs(12 * 3600), &clove_core::Silent);
        }
    });
}

/// Runs one operation to completion on the calling thread.
pub fn run(op: &OpRequest, r: &dyn clove_core::Reporter) -> anyhow::Result<serde_json::Value> {
    Ok(match op {
        OpRequest::Init { root } => {
            let c = Clove::discover(root)?;
            let meta = c.init(r)?;
            c.spawn_spare_fill();
            serde_json::to_value(meta)?
        }
        OpRequest::Refresh { root } => {
            let c = Clove::open(root)?;
            let meta = c.refresh(r)?;
            c.spawn_spare_fill();
            serde_json::to_value(meta)?
        }
        OpRequest::New {
            root,
            branch,
            base,
            name,
            no_setup,
            detach,
            group,
        } => {
            let opts = NewOptions {
                branch: branch.clone().filter(|s| !s.trim().is_empty()),
                base: base.clone().filter(|s| !s.trim().is_empty()),
                name: name.clone().filter(|s| !s.trim().is_empty()),
                detach: *detach,
                no_setup: *no_setup,
                fetch: None,
                group: group.clone().filter(|s| !s.trim().is_empty()),
                ..Default::default()
            };
            let c = Clove::open(root)?;
            let info = c.new_clone(&opts, r)?;
            c.spawn_spare_fill();
            serde_json::to_value(info)?
        }
        OpRequest::Remove {
            root,
            name,
            force,
            delete_branch,
            no_teardown,
            force_unmount,
        } => {
            let c = Clove::open(root)?;
            if *force_unmount {
                c.force_remove_busy(name, r)?;
                return Ok(trashed(&c, name));
            }
            let opts = RemoveOptions {
                force: *force,
                delete_branch: *delete_branch,
                branch_merged: false,
                unlock: false,
                teardown: if *no_teardown {
                    clove_core::Teardown::Skip
                } else {
                    clove_core::Teardown::Run
                },
                ..Default::default()
            };
            match c.remove_or_defer(name, &opts, r)? {
                clove_core::Removal::Removed => trashed(&c, name),
                clove_core::Removal::WhenFree(users) => {
                    remove_when_free(root);
                    serde_json::json!({ "when_free": users })
                }
            }
        }
        OpRequest::Close {
            root,
            name,
            force,
            keep_remote,
            comment,
        } => {
            let opts = clove_core::CloseOptions {
                force: *force,
                keep_remote: *keep_remote,
                comment: comment.clone(),
            };
            let c = Clove::open(root)?;
            let plan = c.close_plan(name, &opts)?;
            let done = c.close(&plan, &opts, r)?;
            if !done.when_free.is_empty() {
                remove_when_free(root);
            }
            serde_json::to_value(done)?
        }
        OpRequest::RemoveWorktree {
            root,
            path,
            delete_branch,
            force,
            unlock,
        } => {
            let opts = RemoveOptions {
                delete_branch: *delete_branch,
                force: *force,
                unlock: *unlock,
                ..Default::default()
            };
            Clove::open(root)?.remove_worktree(path, &opts, r)?;
            serde_json::Value::Null
        }
        OpRequest::Adopt { root, path, name } => {
            let opts = clove_core::AdoptOptions {
                name: name.clone().filter(|s| !s.trim().is_empty()),
                no_setup: false,
            };
            serde_json::to_value(Clove::open(root)?.adopt(path, &opts, r)?)?
        }
        OpRequest::Deinit { root, all, force } => {
            let c = Clove::open(root)?;
            let out = if *all {
                serde_json::to_value(c.deinit_all(*force, r)?)?
            } else {
                c.deinit(r)?;
                serde_json::Value::Null
            };
            // Drops the repo from the service's watch list.
            let _ = clove_core::service::sync();
            out
        }
        OpRequest::MoveLiveIn { root } => {
            let c = Clove::open(root)?;
            let meta = c.move_live_in(r)?;
            Clove::open(root)?.spawn_spare_fill();
            let _ = clove_core::service::sync();
            serde_json::to_value(meta)?
        }
        OpRequest::Fork { root, from, name } => {
            let c = Clove::open(root)?;
            let info = match name.clone().filter(|s| !s.trim().is_empty()) {
                Some(n) => c
                    .fork(
                        from,
                        &clove_core::ForkOptions {
                            names: vec![n],
                            ..Default::default()
                        },
                        r,
                    )?
                    .pop(),
                None => Some(c.fork_auto(from, r)?),
            };
            serde_json::to_value(info)?
        }
        OpRequest::Rewind {
            root,
            name,
            id,
            force,
        } => {
            let opts = clove_core::RewindOptions {
                id: id.clone(),
                force: *force,
                no_save: false,
            };
            serde_json::to_value(Clove::open(root)?.rewind(name, &opts, r)?)?
        }
        OpRequest::Update {
            root,
            name,
            step,
            autostash,
        } => {
            let c = Clove::open(root)?;
            match step {
                UpdateStep::Run => {
                    let opts = clove_core::update::UpdateOptions {
                        autostash: autostash.then_some(true),
                        ..Default::default()
                    };
                    serde_json::to_value(c.update(name, &opts, r)?)?
                }
                UpdateStep::Continue => serde_json::to_value(c.update_continue(name, r)?)?,
                UpdateStep::Abort => {
                    c.update_abort(name)?;
                    serde_json::Value::Null
                }
            }
        }
    })
}
