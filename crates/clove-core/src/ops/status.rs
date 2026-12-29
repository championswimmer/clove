//! Read-only views: clone info, lists, repo status and summary, golden
//! freshness, branch candidates, name resolution.

use super::RefreshProgress;
use super::remove::PENDING_FILE;
use super::setup::step_hash;
use crate::backend::Backend;
use crate::config::Step;
use crate::git;
use crate::repo::{CloneInfo, Clove, GoldenMeta, sanitize_name};
use crate::util::now_unix;
use anyhow::{Result, bail};
use serde::Serialize;
use std::path::PathBuf;

/// How current the golden image is, against the configured policy.
#[derive(Debug, Clone, Serialize)]
pub struct Freshness {
    pub age_secs: u64,
    /// Commits on the base not in the golden image (as of the last fetch).
    pub behind: Option<u32>,
    pub stale: bool,
    /// Steps a new clone would rerun: their watched paths changed on the base
    /// since the golden commit, or their definition changed since it was built.
    pub changed_steps: Vec<String>,
    /// Why it is stale, for display.
    pub reason: Option<String>,
    /// Pid of a refresh in progress.
    pub refreshing: Option<u32>,
    /// When a refresh was last cancelled at the base's current commit: auto
    /// refresh waits for the base to move.
    pub cancelled_at: Option<u64>,
}

/// A cheap overview of a repo for lists of repos: no git status per clone.
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct RepoSummary {
    pub clones: usize,
    pub mounted: usize,
    /// None: no golden image yet (`clove init`).
    pub generation: Option<u32>,
    pub stale: bool,
    pub refreshing: bool,
    /// Clones the last PR check found merged and clean.
    pub prunable: usize,
}

/// An existing branch `new` can check out.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BranchCandidate {
    pub name: String,
    /// Only on origin; `new` creates a local tracking branch.
    pub remote: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct GoldenStatus {
    #[serde(flatten)]
    pub meta: GoldenMeta,
    pub age_secs: u64,
    /// Commits on base not yet in the golden image.
    pub behind: Option<u32>,
    pub image_bytes: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct RepoStatus {
    pub name: String,
    pub root: PathBuf,
    pub id: String,
    pub state: PathBuf,
    pub clone_root: PathBuf,
    /// Linux: set when `clone_root` in the config names another folder.
    pub live_in_drift: Option<crate::live_in::LiveInDrift>,
    pub base: String,
    pub backend: Option<Backend>,
    pub golden: Option<GoldenStatus>,
    pub clones: usize,
    pub mounted: usize,
    pub steps: Vec<Step>,
    pub steps_detected: bool,
    pub freshness: Option<Freshness>,
    /// A golden build running now, by this process or another (the service).
    pub refresh: Option<RefreshProgress>,
    /// Files clove copies from the main checkout into the golden image and clones.
    pub copy: Vec<String>,
    pub trash: crate::trash::TrashSummary,
}

impl Clove {
    pub fn summary(&self) -> RepoSummary {
        let names = self.clone_names().unwrap_or_default();
        let store = self.record().ok().flatten().and_then(|r| r.backend.store().ok());
        let mounted = names
            .iter()
            .filter(|n| store.is_some_and(|s| s.clone_attached(&self.layout(), n, &self.mount_of(n))))
            .count();
        let fresh = self.freshness().ok().flatten();
        RepoSummary {
            clones: names.len(),
            mounted,
            generation: self.golden_meta().ok().flatten().map(|m| m.generation),
            stale: fresh.as_ref().is_some_and(|f| f.stale),
            refreshing: self.refreshing().is_some(),
            prunable: self.prune_cache().map_or(0, |p| {
                p.checks
                    .iter()
                    .filter(|m| m.verdict == crate::prune::Verdict::Prune && names.contains(&m.clone))
                    .count()
            }),
        }
    }

    /// Golden image age and distance from its base, judged against `[refresh]`.
    /// The main signal is steps: the image is stale as soon as a new clone would
    /// have to rerun one. Commit count and age are a safety net.
    pub fn freshness(&self) -> Result<Option<Freshness>> {
        let Some(meta) = self.golden_meta()? else {
            return Ok(None);
        };
        let age_secs = now_unix().saturating_sub(meta.created_at);
        let base = &self.config.base;
        // A function of the golden commit, the base's position and the steps.
        let steps_key: Vec<String> = self.config.steps.iter().map(step_hash).collect();
        let key = format!(
            "freshness:{}:{}:{base}:{}",
            self.root.display(),
            meta.commit,
            steps_key.join(",")
        );
        let (behind, changed) =
            crate::memo::get(&key, &[crate::memo::Dep::git_ref(&self.common_dir, base)], || {
                let behind = git::count_commits(&self.root, &format!("{}..{base}", meta.commit));
                let changed = if behind.unwrap_or(0) > 0 || !meta.step_hashes.is_empty() {
                    self.changed_steps(&meta)
                } else {
                    vec![]
                };
                (behind, changed)
            });
        let policy = &self.config.refresh;
        let reason = if let Some((name, n)) = changed.first() {
            let names: Vec<&str> = changed.iter().map(|(s, _)| s.as_str()).collect();
            Some(match (changed.len(), n) {
                (1, 0) => format!("step {name} changed"),
                (1, n) => format!(
                    "{name} inputs changed in {n} commit{}",
                    if *n == 1 { "" } else { "s" }
                ),
                _ => format!("{} would rerun", names.join(", ")),
            })
        } else if behind.is_some_and(|b| b > policy.max_behind) {
            Some(format!("{} commits behind {base}", behind.unwrap_or(0)))
        } else if age_secs > policy.max_age_secs {
            Some(format!("{} old", crate::util::human_age(age_secs)))
        } else if meta.base != *base {
            Some(format!("built from {}, config says {base}", meta.base))
        } else {
            None
        };
        Ok(Some(Freshness {
            age_secs,
            behind,
            stale: reason.is_some(),
            changed_steps: changed.into_iter().map(|(s, _)| s).collect(),
            reason,
            refreshing: self.refreshing(),
            cancelled_at: self.refresh_cancelled().map(|c| c.at),
        }))
    }

    /// Steps with watched paths whose inputs moved between the golden commit and
    /// the base, with the number of commits that touched them (0: the step's
    /// definition changed). Steps without `watch` always run, so they never count.
    fn changed_steps(&self, meta: &GoldenMeta) -> Vec<(String, u32)> {
        let base = &self.config.base;
        let mut out = vec![];
        // One diff over every step's watched paths settles the common case
        // (nothing moved) without a git call per step; the same commit needs
        // none. Changed step definitions are found below either way.
        let watched: Vec<&str> = self
            .config
            .steps
            .iter()
            .filter(|s| s.warm.is_some() || s.setup.is_some())
            .flat_map(|s| s.watch.iter().map(String::as_str))
            .collect();
        let at_base = git::commit_of(&self.root, base).as_deref() == Some(meta.commit.as_str());
        let inputs_moved = !at_base && git::any_changed(&self.root, &meta.commit, base, &watched);
        for step in &self.config.steps {
            if step.watch.is_empty() || (step.warm.is_none() && step.setup.is_none()) {
                continue;
            }
            // Images from before step hashes were recorded have an empty map.
            if !meta.step_hashes.is_empty() && meta.step_hashes.get(&step.name) != Some(&step_hash(step)) {
                out.push((step.name.clone(), 0));
                continue;
            }
            if !inputs_moved {
                continue;
            }
            let mut args = vec!["diff", "--quiet", meta.commit.as_str(), base.as_str(), "--"];
            args.extend(step.watch.iter().map(String::as_str));
            if git::ok(&self.root, &args) {
                continue;
            }
            let range = format!("{}..{base}", meta.commit);
            let mut args = vec!["rev-list", "--count", range.as_str(), "--"];
            args.extend(step.watch.iter().map(String::as_str));
            let n = git::out(&self.root, &args)
                .ok()
                .and_then(|s| s.trim().parse().ok())
                .unwrap_or(1)
                .max(1);
            out.push((step.name.clone(), n));
        }
        out
    }

    /// With `status` in a UI (see [`crate::memo::serve_saved`]), the status
    /// may be the last known one; see [`CloneInfo::status_pending`].
    pub fn info(&self, name: &str, status: bool) -> Result<CloneInfo> {
        self.info_with(name, status, true, true)
    }

    /// With the status git gives now, for decisions such as pruning.
    pub fn info_live(&self, name: &str) -> Result<CloneInfo> {
        self.info_with(name, true, false, true)
    }

    /// Branch, head and mount state only: no status, and no sizes.
    pub fn info_bare(&self, name: &str) -> Result<CloneInfo> {
        self.info_with(name, false, true, false)
    }

    fn info_with(&self, name: &str, status: bool, saved_ok: bool, sizes: bool) -> Result<CloneInfo> {
        let meta = self.clone_meta(name)?.ok_or_else(|| self.no_clone(name))?;
        let store = self.require_record()?.backend.store()?;
        let mounted = store.clone_attached(&self.layout(), name, &meta.mount);
        let head_file = std::fs::read_to_string(self.clone_admin(name).join("HEAD")).unwrap_or_default();
        let head_file = head_file.trim();
        let (branch, head) = match head_file.strip_prefix("ref: refs/heads/") {
            Some(b) => {
                let r = format!("refs/heads/{b}");
                let head = crate::memo::ref_sha(&self.common_dir, &r)
                    .or_else(|| git::out(&self.root, &["rev-parse", "--verify", "--quiet", &r]).ok());
                (Some(b.to_string()), head)
            }
            // Mid-rebase HEAD is detached; the branch being rebased is in git's state.
            None if !head_file.is_empty() => {
                let admin = self.clone_admin(name);
                let rebasing = ["rebase-merge", "rebase-apply"].iter().find_map(|d| {
                    let s = std::fs::read_to_string(admin.join(d).join("head-name")).ok()?;
                    s.trim().strip_prefix("refs/heads/").map(str::to_string)
                });
                (rebasing, Some(head_file.to_string()))
            }
            None => (meta.branch.clone(), None),
        };
        let (mut dirty, mut ahead, mut behind) = (None, None, None);
        let mut status_pending = false;
        if status && mounted {
            // Reused until the clone's index, HEAD, branch or base moves, or
            // its tree changes (see `memo`).
            use crate::memo::Dep;
            let admin = self.clone_admin(name);
            let mut deps = vec![
                Dep::file(admin.join("HEAD")),
                Dep::file(admin.join("index")),
                Dep::git_ref(&self.common_dir, &meta.base),
            ];
            if let Some(b) = &branch {
                deps.push(Dep::git_ref(&self.common_dir, &format!("refs/heads/{b}")));
            }
            let key = format!("clone-status:{}", meta.path.display());
            let recheck = |v: &(Option<bool>, Option<u32>, Option<u32>)| {
                if v.0 == Some(true) {
                    crate::memo::DIRTY_RECHECK
                } else {
                    crate::memo::MIN_RECHECK
                }
            };
            let (path, base) = (meta.path.clone(), meta.base.clone());
            let saved = crate::memo::get_tree_saved(&key, &meta.path, &deps, saved_ok, recheck, move || {
                let dirty = git::is_dirty(&path).ok();
                let (mut ahead, mut behind) = (None, None);
                if let Ok(s) = git::out(
                    &path,
                    &["rev-list", "--left-right", "--count", &format!("{base}...HEAD")],
                ) {
                    let mut it = s.split_whitespace().filter_map(|n| n.parse().ok());
                    behind = it.next();
                    ahead = it.next();
                }
                (dirty, ahead, behind)
            });
            (dirty, ahead, behind) = saved.value.unwrap_or_default();
            status_pending = saved.pending;
        }
        let (image_bytes, own_bytes) = if sizes {
            let image = store.clone_image_bytes(&self.layout(), name, &meta.mount);
            let (own, due) = self.last_own_bytes(name);
            if due && crate::memo::serving_saved() {
                self.measure_due_in_background();
            }
            (image, own)
        } else {
            (0, None)
        };
        let issue = self.clone_issue(name, &meta.path, mounted);
        let placed = meta.placed(self);
        Ok(CloneInfo {
            name: meta.name,
            path: meta.path,
            mounted,
            branch,
            head: head.map(|h| h.chars().take(12).collect()),
            dirty,
            ahead,
            behind,
            image_bytes,
            own_bytes,
            created_at: meta.created_at,
            golden_generation: meta.golden_generation,
            timings: meta.timings,
            total_ms: meta.total_ms,
            failed_steps: meta.failed_steps,
            issue,
            removing_when_free: self.clone_dir(name).join(PENDING_FILE).exists(),
            operation: crate::update::operation(&self.clone_admin(name)),
            status_pending,
            forked_from: meta.forked_from,
            checkpoints: self.checkpoint_count(name),
            port_offset: self.saved_slot(name).map(|s| s * crate::identity::PORT_STRIDE),
            id: self.saved_id(name),
            group: meta.group,
            placed,
        })
    }

    /// Existing branches worth offering for `new`, newest first: local ones,
    /// then origin-only ones. Leaves out the base, agent scaffolding
    /// (`worktree-agent-*`), branches checked out in a worktree (git refuses a
    /// second checkout), and branches already merged: into the base by
    /// ancestry, or by a PR the last check saw merged (squash merges).
    pub fn branch_candidates(&self) -> Vec<BranchCandidate> {
        let base = &self.config.base;
        let base_short = base.split_once('/').map(|(_, b)| b).unwrap_or(base).to_string();
        let lines = |args: &[&str]| -> Vec<String> {
            git::out(&self.root, args)
                .map(|s| s.lines().map(|l| l.trim().to_string()).collect())
                .unwrap_or_default()
        };
        let checked_out: std::collections::HashSet<String> = lines(&["worktree", "list", "--porcelain"])
            .into_iter()
            .filter_map(|l| l.strip_prefix("branch refs/heads/").map(str::to_string))
            .collect();
        let mut merged: std::collections::HashSet<String> =
            lines(&["branch", "--format=%(refname:short)", "--merged", base])
                .into_iter()
                .collect();
        merged.extend(
            lines(&["branch", "-r", "--format=%(refname:short)", "--merged", base])
                .into_iter()
                .filter_map(|r| r.split_once('/').map(|(_, b)| b.to_string())),
        );
        if let Some(p) = self.prune_cache() {
            merged.extend(p.checks.iter().filter_map(|m| {
                let pr = m.pr.as_ref()?;
                (pr.state == crate::prune::PrState::Merged)
                    .then(|| m.branch.clone())
                    .flatten()
            }));
        }
        let skip = |b: &str| {
            b == base_short
                || b == "HEAD"
                || b.starts_with("worktree-agent-")
                || checked_out.contains(b)
                || merged.contains(b)
        };
        let mut seen = std::collections::HashSet::new();
        let mut out = vec![];
        for (args, remote) in [
            (
                &[
                    "for-each-ref",
                    "--sort=-committerdate",
                    "--format=%(refname:short)",
                    "refs/heads",
                ][..],
                false,
            ),
            (
                &[
                    "for-each-ref",
                    "--sort=-committerdate",
                    "--format=%(refname:short)",
                    "refs/remotes/origin",
                ][..],
                true,
            ),
        ] {
            for r in lines(args) {
                let name = if remote {
                    match r.strip_prefix("origin/") {
                        Some(n) => n.to_string(),
                        None => continue,
                    }
                } else {
                    r
                };
                if name.is_empty() || skip(&name) || !seen.insert(name.clone()) {
                    continue;
                }
                out.push(BranchCandidate { name, remote });
            }
        }
        out
    }

    pub fn list(&self, status: bool) -> Result<Vec<CloneInfo>> {
        if self.record()?.is_none() {
            return Ok(vec![]);
        }
        let names = self.clone_names()?;
        let out = names.iter().map(|n| self.info(n, status)).collect();
        if names.iter().any(|n| self.last_own_bytes(n).1) {
            self.measure_due_in_background();
        }
        out
    }

    /// Resolves a clone from a name, a branch, or a path inside a clone.
    pub fn resolve(&self, query: &str) -> Result<String> {
        let names = self.clone_names()?;
        if names.iter().any(|n| n == query) {
            return Ok(query.to_string());
        }
        let s = sanitize_name(query);
        if names.contains(&s) {
            return Ok(s);
        }
        for n in &names {
            if let Ok(Some(m)) = self.clone_meta(n)
                && m.branch.as_deref() == Some(query)
            {
                return Ok(n.clone());
            }
        }
        let p = if query == "." {
            std::env::current_dir()?
        } else {
            PathBuf::from(query)
        };
        if let Ok(p) = p.canonicalize() {
            for n in &names {
                if let Ok(Some(m)) = self.clone_meta(n)
                    && p.starts_with(&m.mount)
                {
                    return Ok(n.clone());
                }
            }
        }
        // Gone: say who removed it and how the branch comes back.
        let gone = self.history().into_iter().find(|e| {
            e.kind == crate::history::Kind::Clone
                && (e.name == query
                    || e.name == s
                    || e.branch.as_deref() == Some(query)
                    || p.starts_with(&e.path))
        });
        if let Some(e) = gone {
            return Err(self.no_clone(&e.name));
        }
        bail!("no clone matches `{query}` (see `clove ls`)")
    }

    /// Commits the base has that the golden image doesn't; remembered until
    /// the base ref moves, and shared by every caller that asks.
    pub fn golden_behind(&self, meta: &GoldenMeta) -> Option<u32> {
        let range = format!("{}..{}", meta.commit, meta.base);
        crate::memo::get(
            &format!("behind:{}:{range}", self.root.display()),
            &[crate::memo::Dep::git_ref(&self.common_dir, &meta.base)],
            || git::count_commits(&self.root, &range),
        )
    }

    pub fn status(&self) -> Result<RepoStatus> {
        let record = self.record()?;
        let golden = match self.golden_meta()? {
            Some(meta) => {
                let behind = self.golden_behind(&meta);
                let image_bytes = record
                    .as_ref()
                    .and_then(|r| r.backend.store().ok())
                    .map_or(0, |s| {
                        crate::memo::get_aged(
                            &format!("golden-bytes:{}:{}", self.root.display(), meta.generation),
                            crate::memo::SIZE_TTL,
                            || s.golden_bytes(&self.layout(), meta.generation),
                        )
                    });
                Some(GoldenStatus {
                    age_secs: now_unix().saturating_sub(meta.created_at),
                    behind,
                    image_bytes,
                    meta,
                })
            }
            None => None,
        };
        let clones = if record.is_some() {
            self.clone_names()?
                .iter()
                .map(|n| self.info_bare(n))
                .collect::<Result<Vec<_>>>()?
        } else {
            vec![]
        };
        Ok(RepoStatus {
            name: self.name.clone(),
            root: self.root.clone(),
            id: self.id.clone(),
            state: self.state.clone(),
            clone_root: self.clone_root(),
            live_in_drift: self.live_in_drift(),
            base: self.config.base.clone(),
            backend: record.map(|r| r.backend),
            golden,
            mounted: clones.iter().filter(|c| c.mounted).count(),
            clones: clones.len(),
            steps: self.config.steps.clone(),
            steps_detected: self.config.steps_detected,
            freshness: self.freshness()?,
            refresh: self.refresh_progress(),
            copy: self.golden_meta()?.map(|g| g.copied).unwrap_or_default(),
            trash: self.trash_summary(),
        })
    }
}
