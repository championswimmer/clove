//! The commands the app sends, as plain functions: the desktop app runs them
//! in process, `clove serve --stdio` for an app on another computer.

use crate::Sink;
use anyhow::Result;
use clove_core::doctor::{self, Check};
use clove_core::settings::{self, FieldState, Layer};
use clove_core::{CloneInfo, Clove, Config, Freshness, MergeCheck, OtherWorktree, RepoStatus, known_repos};
use serde::Serialize;
use std::path::PathBuf;
use std::sync::Arc;

#[derive(Serialize)]
pub struct RepoSummary {
    pub id: String,
    pub name: String,
    pub root: PathBuf,
    pub clones: usize,
    pub mounted: usize,
    pub generation: Option<u32>,
    pub behind: Option<u32>,
    /// A new clone would rerun a step, or past the age/commit safety net.
    pub stale: bool,
    pub refreshing: bool,
    /// Clones the last PR check found merged and clean.
    pub prunable: usize,
    pub error: Option<String>,
}

/// A known repo without asking git: enough to draw the sidebar and a repo's
/// page while `repos` works out the rest.
#[derive(Serialize)]
pub struct RepoRef {
    pub id: String,
    pub name: String,
    pub root: PathBuf,
}

pub fn repo_list() -> Result<Vec<RepoRef>> {
    Ok(known_repos()
        .into_iter()
        .map(|r| {
            // Same root, name and id as `Clove::open`, which `repos` uses.
            let root = r.root.canonicalize().unwrap_or(r.root);
            let name = root
                .file_name()
                .map_or(r.name, |n| n.to_string_lossy().to_string());
            RepoRef {
                id: clove_core::repo::repo_id(&root, &name),
                name,
                root,
            }
        })
        .collect())
}

/// Saves the order every surface lists repos in: `roots` first, the rest after.
pub fn set_repo_order(roots: Vec<PathBuf>) -> Result<()> {
    clove_core::repo_order::set(&roots).map(|_| ())
}

/// One thread per repo: each costs a few git calls, and a cold disk made
/// them add up to seconds at startup.
pub fn repos() -> Result<Vec<RepoSummary>> {
    let known = known_repos();
    Ok(std::thread::scope(|s| {
        let handles: Vec<_> = known
            .into_iter()
            .map(|r| s.spawn(move || repo_summary(r)))
            .collect();
        handles
            .into_iter()
            .map(|h| h.join().expect("repo summary thread panicked"))
            .collect()
    }))
}

/// What `status()` would report for the sidebar, without its disk usage
/// figures and per-clone info, which the list does not show.
fn repo_summary(r: clove_core::RepoRecord) -> RepoSummary {
    let id = clove_core::repo::repo_id(&r.root, &r.name);
    let read = |c: &Clove| -> anyhow::Result<(Option<u32>, Option<u32>)> {
        c.record()?;
        // `status()` fails on a clone without metadata; so does this.
        for n in c.clone_names()? {
            if c.clone_meta(&n)?.is_none() {
                return Err(c.no_clone(&n));
            }
        }
        c.freshness()?;
        let Some(meta) = c.golden_meta()? else {
            return Ok((None, None));
        };
        let behind = c.golden_behind(&meta);
        Ok((Some(meta.generation), behind))
    };
    match Clove::open(&r.root).and_then(|c| Ok((read(&c)?, c.summary(), c))) {
        Ok(((generation, behind), sum, c)) => RepoSummary {
            id: c.id,
            name: c.name,
            root: c.root,
            clones: sum.clones,
            mounted: sum.mounted,
            generation,
            behind,
            stale: sum.stale,
            refreshing: sum.refreshing,
            prunable: sum.prunable,
            error: None,
        },
        Err(e) => RepoSummary {
            id,
            name: r.name,
            root: r.root,
            clones: 0,
            mounted: 0,
            generation: None,
            behind: None,
            stale: false,
            refreshing: false,
            prunable: 0,
            error: Some(format!("{e:#}")),
        },
    }
}

/// Drops remembered git answers: a manual refresh asks git again.
pub fn forget_cache() -> Result<()> {
    clove_core::memo::clear();
    Ok(())
}

pub fn repo_status(root: PathBuf) -> Result<RepoStatus> {
    Clove::open(&root)?.status()
}

pub fn clones(root: PathBuf, status: bool) -> Result<Vec<CloneInfo>> {
    Clove::open(&root)?.list(status)
}

/// The repo's plain git worktrees: not the main checkout, clones or golden.
pub fn worktrees(root: PathBuf, status: bool) -> Result<Vec<OtherWorktree>> {
    Clove::open(&root)?.other_worktrees(status)
}

#[derive(Serialize)]
pub struct Refs {
    pub base: String,
    pub refs: Vec<clove_core::GitRef>,
}

/// Branches, remote branches and tags, newest first, for autocomplete.
pub fn refs(root: PathBuf) -> Result<Refs> {
    let c = Clove::open(&root)?;
    let refs = c.refs(Some(400))?;
    Ok(Refs {
        base: c.config.base.clone(),
        refs,
    })
}

pub fn doctor_machine() -> Result<Vec<Check>> {
    Ok(doctor::machine())
}

pub fn doctor_repo(root: PathBuf) -> Result<Vec<Check>> {
    Ok(doctor::repo(&Clove::open(&root)?))
}

pub fn gc(root: PathBuf, apply: bool) -> Result<Vec<String>> {
    Clove::open(&root)?.gc(apply)
}

pub fn mount_clone(root: PathBuf, name: String) -> Result<PathBuf> {
    Clove::open(&root)?.mount(&name)
}

pub fn unmount_clone(root: PathBuf, name: String, force: bool) -> Result<()> {
    Clove::open(&root)?.unmount(&name, force)
}

/// Renames a clone (`clove rename`). The branch follows unless `keep_branch`;
/// refuses while processes use the clone unless `force`.
/// The repo's groups with their clones, and the groups branch names suggest.
pub fn clone_groups(root: PathBuf) -> Result<clove_core::groups::Groups> {
    Clove::open(&root)?.clone_groups()
}

/// Files clones under `group`, or takes them out of theirs with null.
pub fn set_group(root: PathBuf, clones: Vec<String>, group: Option<String>) -> Result<Vec<String>> {
    Clove::open(&root)?.set_group(&clones, group.as_deref())
}

pub fn rename_group(root: PathBuf, name: String, new_name: String) -> Result<clove_core::groups::Group> {
    Clove::open(&root)?.rename_group(&name, &new_name)
}

pub fn set_group_color(root: PathBuf, name: String, color: String) -> Result<clove_core::groups::Group> {
    Clove::open(&root)?.set_group_color(&name, &color)
}

/// Dissolves a group; its clones stay, ungrouped.
pub fn ungroup(root: PathBuf, name: String) -> Result<Vec<String>> {
    Clove::open(&root)?.ungroup(&name)
}

pub fn rename_clone(
    root: PathBuf,
    name: String,
    new_name: String,
    keep_branch: bool,
    force: bool,
) -> Result<clove_core::Renamed> {
    let opts = clove_core::RenameOptions {
        branch: if keep_branch {
            clove_core::BranchChoice::Keep
        } else {
            clove_core::BranchChoice::Auto
        },
        force,
        ignore_pids: vec![],
    };
    Clove::open(&root)?.rename(&name, &new_name, &opts, &clove_core::Silent)
}

#[derive(Serialize)]
pub struct Discovered {
    pub root: PathBuf,
    pub name: String,
    pub initialized: bool,
    pub base: String,
    pub steps: Vec<String>,
}

/// Resolves a folder the user picked to its repository, without changing anything.
pub fn discover(dir: PathBuf) -> Result<Discovered> {
    let c = Clove::discover(&dir)?;
    Ok(Discovered {
        initialized: c.record()?.is_some(),
        base: c.config.base.clone(),
        steps: c.config.steps.iter().map(|s| s.name.clone()).collect(),
        root: c.root,
        name: c.name,
    })
}

/// Git repos clove doesn't manage yet, found in the usual code folders.
pub fn repo_candidates() -> Result<Vec<clove_core::RepoCandidate>> {
    Ok(clove_core::candidates::find())
}

/// What `init` would do for the repo containing `dir`, without changing anything.
pub fn init_preview(dir: PathBuf) -> Result<clove_core::InitPreview> {
    let dir = match dir.strip_prefix("~") {
        Ok(rest) => clove_core::util::home().join(rest),
        Err(_) => dir,
    };
    clove_core::preview::init_preview(&dir)
}

#[derive(Serialize)]
pub struct ConfigLayer {
    pub label: &'static str,
    pub path: PathBuf,
    pub exists: bool,
}

#[derive(Serialize)]
pub struct RepoConfig {
    pub config: Config,
    /// Lowest precedence first: all repos, team, you for this repo.
    pub layers: Vec<ConfigLayer>,
    /// Files copied into clones (configured, or detected when `config.copy` is null).
    pub copy: Vec<String>,
    pub freshness: Option<Freshness>,
    /// clove's state folder on this machine.
    pub state_home: PathBuf,
    /// Every editable setting with its value per layer (see clove_core::settings).
    pub fields: Vec<FieldState>,
}

/// The resolved config for the settings page, with where each layer lives.
pub fn repo_config(root: PathBuf) -> Result<RepoConfig> {
    let c = Clove::open(&root)?;
    let status = c.status()?;
    let layers = clove_core::config::layer_paths(&c.root, &c.name)
        .into_iter()
        .map(|(label, path)| ConfigLayer {
            label,
            exists: path.exists(),
            path,
        })
        .collect();
    Ok(RepoConfig {
        fields: settings::fields(&c.root, &c.name, &c.config)?,
        config: c.config.clone(),
        layers,
        copy: status.copy,
        freshness: status.freshness,
        state_home: clove_core::state_home(),
    })
}

/// Sets one setting in one config file, or removes it when `value` is null.
/// Returns what to tell the user.
pub fn config_set(root: PathBuf, layer: Layer, key: String, value: Option<String>) -> Result<String> {
    let c = Clove::open(&root)?;
    let path = layer.path(&c.root, &c.name);
    Ok(match value {
        Some(v) => format!("{key} = {}", settings::set(&path, &key, &v)?),
        None if settings::unset(&path, &key)? => format!("{key} reset"),
        None => format!("{key} isn't set in {}", layer.label()),
    })
}

/// Whether the background service is installed: both launchd agents on
/// macOS, all the systemd user units on Linux.
pub fn service_status() -> Result<bool> {
    Ok(clove_core::service::installed().iter().all(|(_, on)| *on))
}

pub fn service_set(install: bool) -> Result<bool> {
    if install {
        clove_core::service::install(clove_core::service::DEFAULT_EVERY)?;
    } else {
        clove_core::service::uninstall()?;
    }
    Ok(install)
}

/// Whether coding agents know clove; null when none is installed here.
pub fn agents_status() -> Result<Option<clove_core::agents::State>> {
    let ts = clove_core::agents::status()?;
    Ok((!ts.is_empty()).then(|| clove_core::agents::summary(&ts)))
}

/// Refreshes the agent setup after an upgrade, as the CLI does on start;
/// what it (or the service) refreshed, once.
pub fn agents_update() -> Result<Option<clove_core::agent_update::Updated>> {
    Ok(clove_core::agent_update::check(true))
}

#[derive(Serialize)]
pub struct AgentsSetResult {
    state: Option<clove_core::agents::State>,
    opencode_skipped: bool,
    skipped_foreign: usize,
}

/// `clove agents install` / `remove`; returns the new state and install warnings.
pub fn agents_set(install: bool) -> Result<AgentsSetResult> {
    let (opencode_skipped, skipped_foreign) = if install {
        let report = clove_core::agents::install_with_report()?;
        (report.opencode_skipped, report.skipped.len())
    } else {
        clove_core::agents::remove()?;
        (false, 0)
    };
    let ts = clove_core::agents::status()?;
    Ok(AgentsSetResult {
        state: (!ts.is_empty()).then(|| clove_core::agents::summary(&ts)),
        opencode_skipped,
        skipped_foreign,
    })
}

#[derive(Serialize)]
pub struct HistoryEntry {
    pub repo: String,
    pub root: PathBuf,
    #[serde(flatten)]
    pub removed: clove_core::history::Removed,
    /// The command that brings the branch back, when it was deleted.
    pub restore: Option<String>,
    /// The clone is still in the trash: `trash_restore` brings it back.
    pub in_trash: bool,
}

/// What clove removed, newest first, in every repo (`clove log --all-repos`).
pub fn history(limit: usize) -> Result<Vec<HistoryEntry>> {
    let mut v: Vec<HistoryEntry> = known_repos()
        .into_iter()
        .filter_map(|r| Clove::open(&r.root).ok())
        .flat_map(|c| {
            c.history().into_iter().map(move |e| HistoryEntry {
                repo: c.name.clone(),
                root: c.root.clone(),
                restore: e.restore(),
                in_trash: e.trash.as_deref().is_some_and(|id| c.in_trash(id)),
                removed: e,
            })
        })
        .collect();
    v.sort_by_key(|e| std::cmp::Reverse(e.removed.at));
    v.truncate(limit);
    Ok(v)
}

#[derive(Serialize)]
pub struct TrashRow {
    pub repo: String,
    pub root: PathBuf,
    #[serde(flatten)]
    pub item: clove_core::TrashItem,
}

/// Removed clones that can come back, in every repo, newest first (`clove trash`).
pub fn trash() -> Result<Vec<TrashRow>> {
    let mut v: Vec<TrashRow> = known_repos()
        .into_iter()
        .filter_map(|r| Clove::open(&r.root).ok())
        .flat_map(|c| {
            c.trash().into_iter().map(move |item| TrashRow {
                repo: c.name.clone(),
                root: c.root.clone(),
                item,
            })
        })
        .collect();
    v.sort_by_key(|r| std::cmp::Reverse(r.item.entry.at));
    Ok(v)
}

/// Brings a trashed clone back, under `as_name` when given (`clove restore`).
pub fn trash_restore(root: PathBuf, query: String, as_name: Option<String>) -> Result<clove_core::Restored> {
    let as_name = as_name.filter(|n| !n.trim().is_empty());
    Clove::open(&root)?.restore(&query, as_name.as_deref(), &clove_core::Silent)
}

/// Deletes one trash entry for good (`clove trash empty <id>`).
pub fn trash_purge(root: PathBuf, id: String) -> Result<Vec<clove_core::TrashItem>> {
    Clove::open(&root)?.purge_trash(&[id])
}

/// Empties a repo's trash, or only entries older than `older_than` seconds.
/// What "Remove from clove" would delete, and which clones hold work.
pub fn deinit_plan(root: PathBuf) -> Result<clove_core::DeinitPlan> {
    Clove::open(&root)?.deinit_plan()
}

pub fn trash_empty(root: PathBuf, older_than: Option<u64>) -> Result<Vec<clove_core::TrashItem>> {
    Clove::open(&root)?.empty_trash(older_than)
}

/// Where a repo's disk goes, shared blocks counted once (`clove du`).
pub fn disk_usage(root: PathBuf) -> Result<clove_core::RepoUsage> {
    Ok(Clove::open(&root)?.disk_usage())
}

/// Every repo's disk usage, and the disk they are on (`clove du --all-repos`).
pub fn disk_usage_all() -> Result<clove_core::AllUsage> {
    Ok(clove_core::usage::disk_usage_all())
}

/// What a clone (`golden`, `main`) holds, by folder (`clove du --inside`).
pub fn disk_usage_inside(root: PathBuf, what: String) -> Result<clove_core::Inside> {
    Clove::open(&root)?.disk_usage_inside(&what)
}

#[derive(Serialize)]
pub struct RepoStats {
    pub repo: String,
    pub root: PathBuf,
    pub stats: clove_core::stats::Stats,
    /// The newest creations, newest first.
    pub created: Vec<clove_core::stats::Created>,
    pub golden_builds: Vec<clove_core::stats::GoldenBuild>,
}

/// How fast clones come, per repo (`clove stats --all-repos`).
pub fn stats(limit: usize) -> Result<Vec<RepoStats>> {
    Ok(known_repos()
        .into_iter()
        .filter_map(|r| Clove::open(&r.root).ok())
        .map(|c| {
            let created = c.created();
            let golden_builds = c.golden_builds();
            let stats = clove_core::stats::stats(&created, &golden_builds);
            RepoStats {
                repo: c.name.clone(),
                root: c.root.clone(),
                stats,
                created: created.into_iter().take(limit).collect(),
                golden_builds,
            }
        })
        .collect())
}

/// The last PR check per clone (from `clove prune`, the service, or cleanup).
pub fn prs(root: PathBuf) -> Result<Vec<MergeCheck>> {
    Ok(Clove::open(&root)?
        .prune_cache()
        .map(|p| p.checks)
        .unwrap_or_default())
}

/// Existing branches worth offering for a new clone (same rules as the CLI
/// and TUI: no base, scaffolding, merged or checked-out branches).
pub fn branch_candidates(root: PathBuf) -> Result<Vec<clove_core::BranchCandidate>> {
    Ok(Clove::open(&root)?.branch_candidates())
}

/// The clones' PR checks: the service's (or another UI's) recent ones from
/// the cache, else (or with `force`) a fresh GitHub check, without mounting
/// any, that lands in the cache `prs` reads.
/// Asks the golden build running now (the service's, or the app's own) to
/// stop. None: nothing was running.
pub fn cancel_refresh(root: PathBuf) -> Result<Option<clove_core::RefreshProgress>> {
    Clove::open(&root)?.cancel_refresh()
}

/// The golden build running now, with its steps: cheap enough to poll
/// every second while one runs. None: nothing is running.
pub fn refresh_progress(root: PathBuf) -> Result<Option<clove_core::RefreshProgress>> {
    Ok(Clove::open(&root)?.refresh_progress())
}

/// The last `lines` lines of the running (or last) build's log.
pub fn refresh_log(root: PathBuf, lines: usize) -> Result<Vec<String>> {
    Ok(Clove::open(&root)?.refresh_log(lines))
}

pub fn check_prs(root: PathBuf, force: bool) -> Result<Vec<MergeCheck>> {
    Clove::open(&root)?.pr_checks_for_ui(force)
}

/// Leftovers plus clones and plain worktrees whose PR is merged. `apply`
/// removes the provably merged ones with their branches and the leftovers,
/// like the TUI's cleanup. While it runs, `cleanup-progress` events say how
/// far the PR check is: `{ root, progress }`.
///
/// Listings for one repo run one at a time, and callers that asked while one
/// ran take its answer. The app asks again on every change it sees, and a
/// listing writes the PR cache, which is a change: without this they piled up
/// by the hundred.
pub fn cleanup(sink: Arc<dyn Sink>, root: PathBuf, apply: bool) -> Result<clove_core::Cleanup> {
    let progress = |p: clove_core::prune::CheckProgress| {
        sink.emit(
            "cleanup-progress",
            serde_json::json!({ "root": root, "progress": p }),
        );
    };
    if apply {
        return Clove::open(&root)?.cleanup_with(true, &clove_core::Silent, &progress);
    }
    single_flight(&CLEANUPS, root.clone(), |root| {
        Clove::open(root)?.cleanup_with(false, &clove_core::Silent, &progress)
    })
}

/// The last PR check as a cleanup listing, at once, for the page to show
/// while [`cleanup`] asks again. None before the first check.
pub fn cleanup_cached(root: PathBuf) -> Result<Option<clove_core::Cleanup>> {
    Ok(Clove::open(&root)?.cleanup_cached())
}

type Flights<T> = std::sync::Mutex<
    std::collections::HashMap<PathBuf, Arc<std::sync::Mutex<Option<(std::time::Instant, T)>>>>,
>;

static CLEANUPS: std::sync::LazyLock<Flights<clove_core::Cleanup>> =
    std::sync::LazyLock::new(Default::default);

/// Runs `f` for `key` unless a run that ended after this call began has an answer.
fn single_flight<T: Clone>(
    flights: &Flights<T>,
    key: PathBuf,
    f: impl FnOnce(&PathBuf) -> Result<T>,
) -> Result<T> {
    let asked = std::time::Instant::now();
    let gate = flights
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .entry(key.clone())
        .or_default()
        .clone();
    let mut last = gate.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((at, v)) = last.as_ref()
        && *at >= asked
    {
        return Ok(v.clone());
    }
    let v = f(&key)?;
    *last = Some((std::time::Instant::now(), v.clone()));
    Ok(v)
}

#[derive(Serialize)]
pub struct ShellStatus {
    /// zsh, bash or fish; None when the login shell is something else.
    pub shell: Option<&'static str>,
    pub installed: bool,
    /// The rc file the line goes in.
    pub rc: Option<PathBuf>,
    pub line: Option<&'static str>,
}

fn shell_status_now() -> ShellStatus {
    use clove_core::shellrc;
    let shell = shellrc::detect();
    ShellStatus {
        shell,
        installed: shell.is_some_and(shellrc::installed),
        rc: shell.map(shellrc::path),
        line: shell.map(shellrc::line),
    }
}

/// Whether the shell integration (`clove new`/`cd`/`ui` changing directory) is in the rc file.
pub fn shell_status() -> Result<ShellStatus> {
    Ok(shell_status_now())
}

/// Adds the integration line to the login shell's rc file (no-op when present).
pub fn shell_install() -> Result<ShellStatus> {
    let shell = clove_core::shellrc::detect().ok_or_else(|| {
        anyhow::anyhow!("unsupported login shell: add `clove shell-init` to your rc by hand")
    })?;
    clove_core::shellrc::install(shell)?;
    Ok(shell_status_now())
}

/// A clone's changes against the merge-base with its base, as one git patch.
pub fn clone_diff(root: PathBuf, name: String) -> Result<clove_core::CloneDiff> {
    Clove::open(&root)?.diff(&name)
}

/// One file at `rev`, or in the worktree when `rev` is null: the diff view
/// loads both sides to expand the unchanged lines around a hunk.
pub fn clone_file(root: PathBuf, name: String, rev: Option<String>, path: String) -> Result<String> {
    Clove::open(&root)?.file_at(&name, rev.as_deref(), &path)
}

/// A clone's checkpoints, oldest first (`clove checkpoints`).
pub fn list_checkpoints(root: PathBuf, name: String) -> Result<Vec<clove_core::CheckpointInfo>> {
    Clove::open(&root)?.checkpoints(&name)
}

/// `export` lines for the clone's environment (`clove env`).
pub fn clone_env(root: PathBuf, name: String) -> Result<String> {
    let c = Clove::open(&root)?;
    let path = c.mount(&name)?;
    Ok(clove_core::identity::exports(&c.clone_env(&path, &name)))
}

/// Freezes a clone as it is now (`clove checkpoint`); takes ~50ms, so no op.
pub fn checkpoint_clone(
    root: PathBuf,
    name: String,
    label: Option<String>,
) -> Result<clove_core::CheckpointInfo> {
    let label = label.filter(|l| !l.trim().is_empty());
    Clove::open(&root)?.checkpoint(&name, label.as_deref(), &clove_core::Silent)
}

pub fn drop_checkpoint(root: PathBuf, name: String, id: String) -> Result<()> {
    Clove::open(&root)?.drop_checkpoint(&name, &id)
}

/// The processes using each clone of the repo (an unmounted one has none).
/// One lsof for all: ~130ms on macOS whatever the clone count, so the app
/// polls it only while its window is in front (see `useProcesses`).
pub fn clone_processes(
    root: PathBuf,
) -> Result<std::collections::BTreeMap<String, Vec<clove_core::CloneProcess>>> {
    Clove::open(&root)?.processes(&[])
}

/// Stops processes using a clone (`clove ps --stop`): `pids`, or every one
/// clove may stop when null. Waits up to 3s for them to exit.
pub fn stop_processes(
    root: PathBuf,
    name: String,
    pids: Option<Vec<i32>>,
    kill: bool,
) -> Result<clove_core::Stopped> {
    Clove::open(&root)?.stop_processes(&name, pids.as_deref(), kill)
}

/// The agents clove reads sessions from (`clove_core::sessions::sources`):
/// id, label and glyph for the UI's icons, and whether each is installed here.
#[derive(Serialize)]
pub struct SessionSourceInfo {
    pub id: &'static str,
    pub label: &'static str,
    pub glyph: &'static str,
    pub installed: bool,
    pub can_read: bool,
    pub can_resume: bool,
}

pub fn session_sources() -> Result<Vec<SessionSourceInfo>> {
    let home = clove_core::util::home();
    Ok(clove_core::sessions::sources()
        .map(|s| SessionSourceInfo {
            id: s.id,
            label: s.label(),
            glyph: s.glyph(),
            installed: s.installed(&home),
            can_read: s.conversation.is_some(),
            can_resume: s.resume.is_some(),
        })
        .collect())
}

/// Agent sessions linked to each clone of the repo. Refreshes the index
/// first: the bytes appended since the last look (ms when warm), or the
/// last 30 days of logs on the very first call (about a second).
pub fn clone_sessions(root: PathBuf) -> Result<clove_core::sessions::Links> {
    Ok(Clove::open(&root)?.sessions()?.0)
}

/// Setup suggestions learned from the agent sessions that ran in the repo's
/// clones (`clove suggest`). The first call reads each session; later ones
/// only the logs that changed.
pub fn setup_suggestions(root: PathBuf) -> Result<clove_core::suggest::Report> {
    Clove::open(&root)?.suggestions()
}

/// Adds suggestion `name` to the personal config for the repo
/// (`~/.config/clove/repos/<repo>.toml`); returns that file.
pub fn apply_suggestion(root: PathBuf, name: String) -> Result<PathBuf> {
    let c = Clove::open(&root)?;
    let r = c.suggestions()?;
    let s = r
        .suggestions
        .iter()
        .find(|s| s.name == name)
        .ok_or_else(|| anyhow::anyhow!("no suggestion named {name}"))?;
    c.apply_suggestion(s)
}

/// A page of a session's conversation: the `limit` lines before `end`
/// (the last ones when null), or from `start` on when given (a live tail). The log's line index stays in memory, so
/// paging back through a 500 MB log reads only the lines asked for.
#[derive(Serialize)]
pub struct ConversationPage {
    pub session: clove_core::sessions::Session,
    #[serde(flatten)]
    pub page: clove_core::sessions::conv::Page,
}

static TRANSCRIPTS: std::sync::LazyLock<
    std::sync::Mutex<std::collections::HashMap<PathBuf, clove_core::sessions::conv::Transcript>>,
> = std::sync::LazyLock::new(Default::default);

pub fn session_conversation(
    id: String,
    end: Option<usize>,
    limit: usize,
    start: Option<usize>,
) -> Result<ConversationPage> {
    let (_, session, _) = clove_core::sessions::lookup(&id)?;
    let mut cache = TRANSCRIPTS
        .lock()
        .map_err(|_| anyhow::anyhow!("transcript cache poisoned"))?;
    let t = match cache.entry(session.log.clone()) {
        std::collections::hash_map::Entry::Occupied(e) => {
            let t = e.into_mut();
            t.grow()?;
            t
        }
        std::collections::hash_map::Entry::Vacant(v) => {
            v.insert(clove_core::sessions::conv::Transcript::open(&session)?)
        }
    };
    let limit = limit.clamp(1, 2000);
    let page = match start {
        Some(start) => t.after(start, limit)?,
        None => t.page(end, limit)?,
    };
    Ok(ConversationPage { session, page })
}

/// A conversation being watched for appends, and how many views follow it.
struct Watching {
    _watch: clove_core::sessions::conv::LogWatch,
    views: usize,
}

static WATCHES: std::sync::LazyLock<std::sync::Mutex<std::collections::HashMap<String, Watching>>> =
    std::sync::LazyLock::new(Default::default);

/// Lines appended to a watched conversation, from `start` (the old end).
#[derive(Serialize, Clone)]
pub struct ConversationAppended {
    pub id: String,
    pub items: Vec<clove_core::sessions::conv::Item>,
    pub start: usize,
    pub end: usize,
    pub total: usize,
}

/// Reads what was appended to a session's log and tells the windows.
fn emit_appended(sink: &dyn Sink, id: &str, log: &std::path::Path) {
    let page = {
        let Ok(mut cache) = TRANSCRIPTS.lock() else {
            return;
        };
        let Some(t) = cache.get_mut(log) else { return };
        let from = t.len();
        match t.appended(from) {
            Ok(Some(p)) => p,
            _ => return,
        }
    };
    sink.emit(
        "conversation-appended",
        crate::json(&ConversationAppended {
            id: id.to_string(),
            items: page.items,
            start: page.start,
            end: page.end,
            total: page.total,
        }),
    );
}

/// Follows a session's log: on writes (settled for 150ms) the new lines go
/// out as `conversation-appended`. One watch per session, shared by views.
pub fn session_watch(sink: Arc<dyn Sink>, id: String) -> Result<()> {
    let mut watches = WATCHES
        .lock()
        .map_err(|_| anyhow::anyhow!("watch list poisoned"))?;
    if let Some(w) = watches.get_mut(&id) {
        w.views += 1;
        return Ok(());
    }
    let (_, session, _) = clove_core::sessions::lookup(&id)?;
    let path = {
        let mut cache = TRANSCRIPTS
            .lock()
            .map_err(|_| anyhow::anyhow!("transcript cache poisoned"))?;
        if !cache.contains_key(&session.log) {
            let t = clove_core::sessions::conv::Transcript::open(&session)?;
            cache.insert(session.log.clone(), t);
        }
        (session.log.clone(), cache[&session.log].path.clone())
    };
    let (key, file) = path;
    let who = id.clone();
    let watch =
        clove_core::sessions::conv::watch_log(&file, std::time::Duration::from_millis(150), move || {
            emit_appended(sink.as_ref(), &who, &key)
        })?;
    watches.insert(
        id,
        Watching {
            _watch: watch,
            views: 1,
        },
    );
    Ok(())
}

/// A view stops following; the watch ends with the last one.
pub fn session_unwatch(id: String) -> Result<()> {
    let mut watches = WATCHES
        .lock()
        .map_err(|_| anyhow::anyhow!("watch list poisoned"))?;
    if let Some(w) = watches.get_mut(&id) {
        w.views = w.views.saturating_sub(1);
        if w.views == 0 {
            watches.remove(&id);
        }
    }
    Ok(())
}

/// The paths a conversation names that exist under the session's folder,
/// each with its full path, so the app links only those.
pub fn session_paths(cwd: PathBuf, paths: Vec<String>) -> Result<Vec<(String, PathBuf)>> {
    Ok(clove_core::sessions::conv::existing_paths(&cwd, &paths))
}

/// Creates a config file from the shared template when missing, so every
/// surface opens the same file.
pub fn ensure_config(path: PathBuf) -> Result<PathBuf> {
    clove_core::config::ensure_file(&path)?;
    Ok(path)
}

/// How to rejoin a session: its folder and the agent's command. Refused
/// while it still runs (a second copy would fight over the session).
#[derive(Serialize)]
pub struct ResumePlan {
    pub cwd: PathBuf,
    /// The agent's command line, for a login shell to run.
    pub command: String,
    /// `cd <cwd> && <command>`, to show the user.
    pub shell: String,
}

pub fn resume_plan(id: String) -> Result<ResumePlan> {
    let (idx, s, f) = clove_core::sessions::lookup(&id)?;
    let plan = clove_core::sessions::resume_plan(&idx, &s, &f)?;
    if let Some(lv) = clove_core::sessions::running(&s.source, &plan) {
        anyhow::bail!("it still runs (pid {}): switch to its terminal", lv.pid);
    }
    plan.ready()?;
    let shell = plan.shell();
    let command = shell
        .split_once(" && ")
        .map_or(shell.as_str(), |(_, c)| c)
        .to_string();
    Ok(ResumePlan {
        cwd: plan.cwd.clone(),
        command,
        shell,
    })
}

/// What a terminal needs to resolve a clone stopped on conflicts: the
/// clone's folder, the resolver (`update.resolver`) and clove's prompt.
#[derive(Serialize)]
pub struct ResolvePlan {
    pub cwd: PathBuf,
    pub resolver: String,
    pub prompt: String,
}

pub fn resolve_plan(root: PathBuf, name: String) -> Result<ResolvePlan> {
    let c = Clove::open(&root)?;
    let resolver = c
        .config
        .update
        .resolver
        .clone()
        .ok_or_else(|| anyhow::anyhow!("update.resolver is off"))?;
    Ok(ResolvePlan {
        prompt: c.resolve_prompt(&name)?,
        cwd: c.info(&name, false)?.path,
        resolver,
    })
}

#[cfg(test)]
mod single_flight_tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn callers_that_ask_during_a_run_share_its_answer() {
        let flights: Flights<usize> = Default::default();
        let runs = AtomicUsize::new(0);
        std::thread::scope(|s| {
            let first = s.spawn(|| {
                single_flight(&flights, "r".into(), |_| {
                    std::thread::sleep(std::time::Duration::from_millis(300));
                    Ok(runs.fetch_add(1, Ordering::SeqCst))
                })
            });
            std::thread::sleep(std::time::Duration::from_millis(50));
            let waiters: Vec<_> = (0..20)
                .map(|_| {
                    s.spawn(|| {
                        single_flight(&flights, "r".into(), |_| Ok(runs.fetch_add(1, Ordering::SeqCst)))
                    })
                })
                .collect();
            assert_eq!(first.join().unwrap().unwrap(), 0);
            for w in waiters {
                assert_eq!(w.join().unwrap().unwrap(), 0);
            }
        });
        assert_eq!(runs.load(Ordering::SeqCst), 1);
        // Asked after the answer: a new run.
        assert_eq!(single_flight(&flights, "r".into(), |_| Ok(7)).unwrap(), 7);
        assert_eq!(single_flight(&flights, "other".into(), |_| Ok(8)).unwrap(), 8);
    }
}
