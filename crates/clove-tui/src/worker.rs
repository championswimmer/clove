//! Background threads: loading repo state, reading refs, running operations.
//! Everything reports back through one channel as [`Msg`]s.

use crate::model::*;
use clove_core::{Clove, Event, known_repos};
use std::panic::AssertUnwindSafe;
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;

/// The repos to offer and which one to start on. Falls back to the first known
/// repo when `start` is not inside one.
pub fn discover(start: &Path) -> (Vec<RepoTab>, usize, Option<String>) {
    let mut tabs = repo_tabs();
    match Clove::discover(start) {
        Ok(c) => {
            let idx = match tabs.iter().position(|t| same(&t.root, &c.root)) {
                Some(i) => i,
                None => {
                    tabs.insert(
                        0,
                        RepoTab {
                            name: c.name.clone(),
                            root: c.root.clone(),
                            summary: None,
                            group: None,
                        },
                    );
                    0
                }
            };
            (tabs, idx, None)
        }
        // With no repo at all the TUI opens on the add-repo screen.
        Err(_) => (tabs, 0, None),
    }
}

fn same(a: &Path, b: &Path) -> bool {
    a == b || a.canonicalize().ok().as_deref() == Some(b)
}

pub fn repo_tabs() -> Vec<RepoTab> {
    let groups = clove_core::repo_groups::list();
    known_repos()
        .into_iter()
        .map(|r| RepoTab {
            summary: Clove::open(&r.root).ok().map(|c| c.summary()),
            group: groups
                .iter()
                .find(|g| g.repos.contains(&r.root))
                .map(|g| g.name.clone()),
            name: r.name,
            root: r.root,
        })
        .collect()
}

/// Repos loaded once already by this process: later loads skip the preview.
static PREVIEWED: std::sync::LazyLock<std::sync::Mutex<std::collections::HashSet<PathBuf>>> =
    std::sync::LazyLock::new(Default::default);

pub fn load(tx: Sender<Msg>, root: PathBuf) {
    std::thread::spawn(move || {
        // The first load of a repo runs git status in every clone, seconds
        // with many: show the list without it first.
        let first = PREVIEWED
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(root.clone());
        if first && let Ok(d) = guarded(|| repo_data(&root, false)) {
            let _ = tx.send(Msg::Preview(d));
        }
        let data = guarded(|| repo_data(&root, true));
        let _ = tx.send(Msg::Loaded {
            root,
            data,
            repos: repo_tabs(),
            service: clove_core::service::installed().iter().all(|(_, on)| *on),
            agents: agents_state(),
        });
    });
}

/// Whether the coding agents here know clove; None when there are none.
pub fn agents_state() -> Option<clove_core::agents::State> {
    let ts = clove_core::agents::status().ok()?;
    (!ts.is_empty()).then(|| clove_core::agents::summary(&ts))
}

fn repo_data(root: &Path, git_status: bool) -> Result<Box<RepoData>, String> {
    let root = root.to_path_buf();
    let c = Clove::open(&root).map_err(|e| format!("{e:#}"))?;
    let status = c.status().map_err(|e| format!("{e:#}"))?;
    let clones = c.list(git_status).map_err(|e| format!("{e:#}"))?;
    let worktrees = c.other_worktrees(git_status).unwrap_or_default();
    let prs = c
        .prune_cache()
        .map(|p| p.checks.into_iter().map(|m| (m.clone.clone(), m)).collect())
        .unwrap_or_default();
    Ok(Box::new(RepoData {
        root: root.clone(),
        summary: c.summary(),
        status,
        clones,
        worktrees,
        fields: c.setting_fields().unwrap_or_default(),
        config: c.config.clone(),
        history: c.history().into_iter().take(200).collect(),
        trash: c.trash(),
        created: c.created(),
        golden_builds: c.golden_builds(),
        operations: c.operation_stats(),
        group_colors: c.group_colors(),
        prs,
        watch: {
            let mut t = c.watch_targets();
            t.push(clove_core::watch::repos_target());
            t
        },
    }))
}

/// Brings the PR checks up to date: from the service's (or another UI's)
/// recent check, else by asking GitHub; a fresh check lands in the prune
/// cache, which the next load reads. `force` always asks GitHub. Unmounted
/// clones are not mounted for this.
pub fn check_prs(tx: Sender<Msg>, root: PathBuf, force: bool) {
    std::thread::spawn(move || {
        let _ = guarded(|| {
            let c = Clove::open(&root).map_err(|e| format!("{e:#}"))?;
            c.pr_checks_for_ui(force).map_err(|e| format!("{e:#}"))
        });
        let _ = tx.send(Msg::PrsChecked);
    });
}

/// The latest release: from the shared cache unless `force`.
pub fn check_agents(tx: Sender<Msg>) {
    std::thread::spawn(move || {
        if let Some(u) = clove_core::agent_update::check(true) {
            let _ = tx.send(Msg::AgentsUpdated(u));
        }
    });
}

pub fn check_upgrade(tx: Sender<Msg>, force: bool) {
    std::thread::spawn(move || {
        if let Ok(status) = guarded(|| Ok::<_, String>(clove_core::upgrade::check(force))) {
            let _ = tx.send(Msg::Upgrade {
                status: Box::new(status),
                forced: force,
            });
        }
    });
}

pub fn load_refs(tx: Sender<Msg>, root: PathBuf) {
    std::thread::spawn(move || {
        let c = Clove::open(&root);
        let refs = c
            .as_ref()
            .ok()
            .and_then(|c| c.refs(None).ok())
            .unwrap_or_default();
        let candidates = c.map(|c| c.branch_candidates()).unwrap_or_default();
        let _ = tx.send(Msg::Refs {
            root,
            refs,
            candidates,
        });
    });
}

pub fn run_task(tx: Sender<Msg>, id: u64, root: Option<PathBuf>, task: Task) {
    std::thread::spawn(move || {
        let events = tx.clone();
        let reporter = move |e: Event| {
            let _ = events.send(Msg::Event(id, e));
        };
        let progress_tx = tx.clone();
        let progress = move |p: clove_core::prune::CheckProgress| {
            let _ = progress_tx.send(Msg::GcProgress(p));
        };
        let res = guarded(|| execute(root.as_deref(), task, &reporter, &progress));
        let _ = tx.send(Msg::Done(id, res));
    });
}

fn execute(
    root: Option<&Path>,
    task: Task,
    r: &dyn clove_core::Reporter,
    progress: &(dyn Fn(clove_core::prune::CheckProgress) + Sync),
) -> Result<Outcome, TaskError> {
    let e = TaskError::from;
    if let Task::Service { install } = task {
        let res = if install {
            clove_core::service::install(clove_core::service::DEFAULT_EVERY).map(|_| ())
        } else {
            clove_core::service::uninstall().map(|_| ())
        };
        return res.map(|_| Outcome::Service(install)).map_err(e);
    }
    if let Task::Agents { install } = task {
        let (opencode_skipped, (skipped_foreign, skipped_links)) = if install {
            let report = clove_core::agents::install_with_report().map_err(e)?;
            (report.opencode_skipped, report.skipped_counts())
        } else {
            clove_core::agents::remove().map_err(e)?;
            (false, (0, 0))
        };
        return Ok(Outcome::Agents {
            state: agents_state(),
            install,
            opencode_skipped,
            skipped_foreign,
            skipped_links,
        });
    }
    if let Task::ShellInstall = task {
        let sh = clove_core::shellrc::detect().ok_or("can't tell your shell from $SHELL")?;
        return clove_core::shellrc::install(sh)
            .map(|(p, changed)| Outcome::ShellInstalled(p, changed))
            .map_err(e);
    }
    if let Task::Upgrade = task {
        return clove_core::upgrade::upgrade(r, &Default::default())
            .map(Outcome::Upgraded)
            .map_err(e);
    }
    if let Task::Feedback(fb) = &task {
        return clove_core::feedback::send(fb)
            .map(|_| Outcome::FeedbackSent)
            .map_err(e);
    }
    if let Task::Doctor = task {
        let mut checks = clove_core::doctor::machine();
        if let Some(root) = root
            && let Ok(c) = Clove::open(root)
        {
            checks.extend(clove_core::doctor::repo(&c));
        }
        return Ok(Outcome::Doctor(checks));
    }
    let root = root.ok_or("no repository")?;
    let c = Clove::open(root).map_err(e)?;
    match task {
        Task::Init => c
            .init(r)
            .inspect(|_| c.spawn_spare_fill())
            .map(Outcome::Golden)
            .map_err(e),
        Task::Refresh => c
            .refresh(r)
            .inspect(|_| c.spawn_spare_fill())
            .map(Outcome::Golden)
            .map_err(e),
        Task::New(opts) => c
            .new_clone(&opts, r)
            .inspect(|_| c.spawn_spare_fill())
            .map(Outcome::Clone)
            .map_err(e),
        Task::Remove { name, opts } => match c.remove_or_defer(&name, &opts, r).map_err(e)? {
            clove_core::Removal::Removed => Ok(Outcome::Removed),
            clove_core::Removal::WhenFree(users) => {
                c.spawn_pending_waiter();
                Ok(Outcome::RemovedWhenFree(users))
            }
        },
        Task::RemoveWorktree {
            path,
            delete_branch,
            force,
            unlock,
            ..
        } => {
            let opts = clove_core::RemoveOptions {
                delete_branch,
                force,
                unlock,
                ..Default::default()
            };
            c.remove_worktree(&path, &opts, r)
                .map(|_| Outcome::Removed)
                .map_err(e)
        }
        Task::RemoveTree { name, opts, forks } => {
            let mut users = vec![];
            // Deepest first, then the clone they came from.
            for n in forks.iter().chain([&name]) {
                match c
                    .remove_or_defer(n, &opts, r)
                    .map_err(|err| err.context(n.clone()))?
                {
                    clove_core::Removal::Removed => {}
                    clove_core::Removal::WhenFree(u) => users.extend(u),
                }
            }
            if users.is_empty() {
                Ok(Outcome::Removed)
            } else {
                c.spawn_pending_waiter();
                users.dedup();
                Ok(Outcome::RemovedWhenFree(users))
            }
        }
        Task::Checkpoint { name } => c.checkpoint(&name, None, r).map(Outcome::Checkpointed).map_err(e),
        Task::Rewind { name, id, force } => {
            let opts = clove_core::RewindOptions {
                id: Some(id),
                force,
                no_save: false,
            };
            c.rewind(&name, &opts, r).map(Outcome::Rewound).map_err(e)
        }
        Task::StopProcs { name, pids, kill } => c
            .stop_processes(&name, pids.as_deref(), kill)
            .map(Outcome::Stopped)
            .map_err(e),
        Task::Fork { from, name } => {
            let opts = clove_core::ForkOptions {
                names: vec![name],
                ..Default::default()
            };
            c.fork(&from, &opts, r)
                .map_err(e)?
                .pop()
                .map(Outcome::Forked)
                .ok_or_else(|| "fork made nothing".into())
        }
        Task::Adopt { path, .. } => c
            .adopt(&path, &clove_core::AdoptOptions::default(), r)
            .map(Outcome::Clone)
            .map_err(e),
        Task::Mount { name } => c.mount(&name).map(Outcome::Mounted).map_err(e),
        Task::Rename {
            name,
            to,
            keep_branch,
            branch,
            force,
        } => {
            let opts = clove_core::RenameOptions {
                branch: match branch {
                    Some(b) => clove_core::BranchChoice::To(b),
                    None if keep_branch => clove_core::BranchChoice::Keep,
                    None => clove_core::BranchChoice::Auto,
                },
                force,
                ignore_pids: vec![],
            };
            c.rename(&name, &to, &opts, r)
                .map(|d| Outcome::Renamed(Box::new(d)))
                .map_err(e)
        }
        Task::Close { name, opts } => c
            .close_plan(&name, &opts)
            .and_then(|plan| c.close(&plan, &opts, r))
            .map(|d| Outcome::Closed(Box::new(d)))
            .map_err(e),
        Task::Update { name, step } => match step {
            UpdateStep::Run | UpdateStep::Autostash => {
                let opts = clove_core::update::UpdateOptions {
                    autostash: (step == UpdateStep::Autostash).then_some(true),
                    ..Default::default()
                };
                c.update(&name, &opts, r).map(|u| Outcome::Updated(Some(u)))
            }
            UpdateStep::Continue => c.update_continue(&name, r).map(|u| Outcome::Updated(Some(u))),
            UpdateStep::Abort => c.update_abort(&name).map(|()| Outcome::Updated(None)),
        }
        .map_err(e),
        Task::Unmount { name } => c.unmount(&name, false).map(|_| Outcome::Unmounted).map_err(e),
        Task::ForceRemove { name } => c
            .force_remove_busy(&name, r)
            .map(|()| Outcome::Removed)
            .map_err(e),
        Task::Gc { apply } => c.cleanup_with(apply, r, progress).map(Outcome::Gc).map_err(e),
        Task::RemoveBranches { names } => c
            .remove_branches(&names, r)
            .map(Outcome::BranchesRemoved)
            .map_err(e),
        Task::DeinitPlan => c
            .deinit_plan()
            .map(|p| Outcome::DeinitPlan(Box::new(p)))
            .map_err(e),
        Task::MoveLiveIn => {
            let meta = c.move_live_in(r).map_err(e)?;
            if let Ok(c) = Clove::open(&c.root) {
                c.spawn_spare_fill();
            }
            let _ = clove_core::service::sync();
            Ok(Outcome::Golden(meta))
        }
        Task::Deinit { force } => {
            let done = c.deinit_all(force, r).map_err(e)?;
            let _ = clove_core::service::sync();
            Ok(Outcome::Deinited(done))
        }
        Task::Restore { query } => c
            .restore(&query, None, r)
            .map(|d| Outcome::Restored(Box::new(d)))
            .map_err(e),
        Task::PurgeTrash { ids } if ids.is_empty() => c.empty_trash(None).map(Outcome::Purged).map_err(e),
        Task::PurgeTrash { ids } => c.purge_trash(&ids).map(Outcome::Purged).map_err(e),
        Task::Doctor
        | Task::Service { .. }
        | Task::Agents { .. }
        | Task::ShellInstall
        | Task::Upgrade
        | Task::Feedback(_) => {
            unreachable!("handled above")
        }
    }
}

/// Turns a panic in a worker into an error message instead of a dead thread.
pub(crate) fn guarded<T, E: From<String>>(f: impl FnOnce() -> Result<T, E>) -> Result<T, E> {
    match std::panic::catch_unwind(AssertUnwindSafe(f)) {
        Ok(r) => r,
        Err(p) => {
            let msg = p
                .downcast_ref::<&str>()
                .map(|s| s.to_string())
                .or_else(|| p.downcast_ref::<String>().cloned())
                .unwrap_or_else(|| "unknown".into());
            Err(format!("internal error: {msg}").into())
        }
    }
}
