//! `new`: reserve the name, copy the image, mount, register, check out, set up.

use super::registration::{drop_admin_registration, lock_reason};
use crate::events::{Event, Reporter, done, timed};
use crate::git;
use crate::repo::{
    CloneInfo, CloneMeta, Clove, GoldenMeta, PLACED_FILE, read_json, sanitize_name, write_json,
};
use crate::util::{FileLock, now_unix};
use anyhow::{Context, Result, bail};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Default)]
pub struct NewOptions {
    /// Branch to check out (created from `base` if it does not exist).
    pub branch: Option<String>,
    /// Start point for a new branch. Default: config base.
    pub base: Option<String>,
    /// Clone name. Default: the branch with `/` turned into `-`.
    pub name: Option<String>,
    /// Detached HEAD at `base` instead of a branch.
    pub detach: bool,
    pub no_setup: bool,
    /// `Some(true)` always fetches, `Some(false)` never; `None` follows config
    /// and skips a fetch made less than `fetch_interval` ago.
    pub fetch: Option<bool>,
    /// The agent sessions asking for it, for PR notices.
    pub made_by: Vec<crate::attention::AgentSession>,
    /// The group to file it under.
    pub group: Option<String>,
    /// Mount it here, an empty or missing folder, instead of under the
    /// clone root; this folder is then the worktree (macOS).
    pub path: Option<PathBuf>,
}

impl Clove {
    /// Creates a clone: O(1) image copy, mount, git registration, branch checkout,
    /// then only the setup steps whose inputs changed since the golden commit.
    pub fn new_clone(&self, opts: &NewOptions, r: &dyn Reporter) -> Result<CloneInfo> {
        self.new_clone_with_request(opts, None, r)
    }

    /// Like `new_clone`, with an optional request ID for cancellation and rollback.
    pub fn new_clone_with_request(
        &self,
        opts: &NewOptions,
        request_id: Option<&str>,
        r: &dyn Reporter,
    ) -> Result<CloneInfo> {
        let started = std::time::Instant::now();
        let record = self.require_record()?;
        let group = opts.group.as_deref().map(crate::groups::check_name).transpose()?;
        let pr = match &opts.branch {
            Some(b) => crate::forge::parse_pr_spec(b)?,
            None => None,
        };
        let branch = match (&opts.branch, opts.detach, &pr) {
            // pr:123 or a PR URL checks out the pull request's head as local branch pr/123.
            (_, _, Some(spec)) => {
                let remote = crate::forge::remote_for_pr(&self.root, &self.config.base, spec)?;
                let number = spec.number;
                let n = number.to_string();
                let local = format!("pr/{n}");
                let name = sanitize_name(opts.name.as_deref().unwrap_or(&local));
                if opts.path.is_none() && self.clone_meta(&name)?.is_some() {
                    bail!("clone `{name}` already exists (`clove rm {name}` to replace it)");
                }
                let pr = crate::forge::pr_ref(&self.root, &self.config.base, number);
                let mut t = vec![];
                timed(r, &mut t, "fetch pr", || {
                    git::run_ok(
                        &self.root,
                        &[
                            "fetch",
                            "--quiet",
                            "--force",
                            &remote,
                            &format!("{pr}:refs/heads/{local}"),
                        ],
                    )
                })
                .with_context(|| format!("fetch pull request {n} from {remote}"))?;
                // The branch tracks the PR's head branch, so `git pull` in the
                // clone picks up new commits and, where allowed, `git push`
                // reaches the PR, even on a contributor's fork.
                let track = crate::forge::pr_tracking(&self.root, &self.config.base, &remote, number);
                git::run_ok(
                    &self.root,
                    &["config", &format!("branch.{local}.remote"), &track.remote],
                )?;
                git::run_ok(
                    &self.root,
                    &["config", &format!("branch.{local}.merge"), &track.merge],
                )?;
                git::push_to_upstream(&self.root, &local, track.push)?;
                if let Some(message) = track.note {
                    r.event(Event::Info { message });
                }
                Some(local)
            }
            (Some(b), _, None) => Some(b.clone()),
            (None, true, None) => None,
            (None, false, None) => Some(crate::names::generate(|n| {
                self.clone_meta(n).ok().flatten().is_none()
                    && !git::ref_exists(&self.root, &format!("refs/heads/{n}"))
            })),
        };
        let name = sanitize_name(opts.name.as_deref().or(branch.as_deref()).unwrap_or("detached"));
        if name.is_empty() {
            bail!("cannot derive a clone name; pass --name");
        }
        let placed = match &opts.path {
            Some(p) => {
                let at = crate::placed::resolve(p)?;
                if let Some(existing) = self.already_placed(&name, &at, branch.as_deref())? {
                    return Ok(existing);
                }
                Some(self.placed_target(&at)?)
            }
            None => None,
        };
        if self.clone_meta(&name)?.is_some() || self.clone_dir(&name).exists() {
            bail!("clone `{name}` already exists (`clove rm {name}` to replace it)");
        }
        let admin = format!("clove-{name}");
        if self.admin_dir(&admin).exists() {
            bail!("Git worktree registration `{admin}` already exists");
        }
        let mount = placed.clone().unwrap_or_else(|| self.clone_mount(&name));
        if mount.exists() && std::fs::read_dir(&mount)?.next().is_some() {
            bail!("{} exists and is not empty", mount.display());
        }
        let made_mount = !mount.exists();
        let base = opts
            .base
            .clone()
            .filter(|b| !b.is_empty())
            .unwrap_or_else(|| self.config.base.clone());
        let wt = match &placed {
            Some(at) => at.clone(),
            None => self.clone_worktree(&name),
        };
        let dir = self.clone_dir(&name);
        let mut timings = vec![];
        let store = record.backend.store()?;
        let cleanup = |e: anyhow::Error| -> anyhow::Error {
            let _ = store.clone_detach(&self.layout(), &name, &mount, true);
            let _ = store.clone_delete(&self.layout(), &name, &mount);
            let _ = drop_admin_registration(&self.admin_dir(&admin), &wt);
            if made_mount {
                let _ = std::fs::remove_dir(&mount);
            }
            let _ = std::fs::remove_dir_all(&dir);
            e
        };

        // Copy the image and the matching index snapshot under the short lock so a
        // concurrent refresh cannot swap generations in between.
        let (golden, claimed, creating) = {
            let _lock = self.lock_reporting(r)?;
            let generation = self
                .current_generation()?
                .context("golden image missing; run `clove init`")?;
            // The refresh builds the next generation aside and swaps it in
            // under this lock: the current one stays whole until then.
            if let Some(pid) = self.refreshing() {
                r.event(Event::Info {
                    message: format!(
                        "the golden image is refreshing (pid {pid}); this clone is from generation {generation}"
                    ),
                });
            }
            let gen_dir = self.golden_gen_dir(generation);
            let meta: GoldenMeta = read_json(&gen_dir.join("meta.json"))?.context("golden meta missing")?;
            // Only clean up after taking ownership of the slot.
            let creating = self
                .reserve_clone(&name, request_id)
                .with_context(|| format!("reserve clone `{name}`"))?;
            // Before the volume mounts there: `gc` finds it if this process dies.
            if let Some(at) = &placed {
                std::fs::write(dir.join(PLACED_FILE), at.to_string_lossy().as_bytes())
                    .map_err(|e| cleanup(e.into()))?;
            }
            // A spare of this generation is already mounted: rename it into place.
            let start = std::time::Instant::now();
            // The spare's mount point can only be renamed within the clone root.
            let claimed = placed.is_none() && self.claim_spare(&meta, &name, &mount);
            if claimed {
                let step = "claim spare";
                r.event(Event::Start { step: step.into() });
                done(r, &mut timings, step, start.elapsed());
            } else {
                timed(r, &mut timings, "clone image", || {
                    store.clone_create(&self.layout(), generation, &name, &mount)
                })
                .inspect_err(|_| {
                    // A failed create can leave someone else's subvolume at the mount path.
                    let _ = std::fs::remove_dir_all(&dir);
                })?;
            }
            for f in ["HEAD", "index"] {
                std::fs::copy(gen_dir.join(f), dir.join(f))
                    .with_context(|| format!("copy {f} from {}", gen_dir.display()))
                    .map_err(cleanup)?;
            }
            (meta, claimed, creating)
        };

        // Fetch runs while the image mounts; both take ~1s.
        let fetch_enabled = opts.fetch;
        let (fetch_timings, attach) = std::thread::scope(|s| {
            let fetch = s.spawn(|| {
                let mut t = vec![];
                let _ = self.fetch_base(r, &mut t, &base, fetch_enabled);
                t
            });
            let mut t = vec![];
            let a = if claimed {
                Ok(())
            } else {
                timed(r, &mut t, "mount", || {
                    store.clone_attach(&self.layout(), &name, &mount)
                })
            };
            (fetch.join().unwrap_or_default(), a.map(|_| t))
        });
        timings.extend(attach.map_err(cleanup)?);
        timings.extend(fetch_timings);

        let result = (|| -> Result<()> {
            if wt == mount {
                crate::placed::flatten(&mount, &self.name)?;
                crate::placed::exclude(&self.common_dir)?;
            }
            self.write_admin(&admin, &wt, &dir, &lock_reason(&name))?;
            timed(r, &mut timings, "checkout", || {
                self.checkout(&wt, branch.as_deref(), &base, &golden.commit)
            })?;
            Ok(())
        })();
        result.map_err(cleanup)?;

        if let Some(n) = git::count_commits(&self.root, &format!("{}..{base}", golden.commit))
            && n > 200
        {
            r.event(Event::Warn {
                message: format!(
                    "the golden image is {n} commits behind {base}, so checkout and setup do more work; `clove refresh` (or `clove service install` to do it nightly)"
                ),
            });
        }
        let _ = self.write_clone_env(&mount, &wt, &name);
        // Fresh copies of local-only files: the golden ones may be older.
        if !golden.copied.is_empty() {
            let files = golden.copied.clone();
            timed(r, &mut timings, "copy files", || {
                self.copy_into(&wt, &files).map(|_| ())
            })
            .map_err(cleanup)?;
        }
        let mut failed = vec![];
        let mut setup_commit = None;
        if !opts.no_setup {
            failed = self.setup(r, &mut timings, &wt, &name, Some((&golden.commit, "golden")));
            setup_commit = git::head_commit(&wt).ok();
        }

        let mut meta = CloneMeta {
            name: name.clone(),
            branch: branch.clone(),
            path: wt.clone(),
            mount: mount.clone(),
            base,
            golden_commit: golden.commit.clone(),
            golden_generation: golden.generation,
            created_at: now_unix(),
            timings,
            total_ms: started.elapsed().as_secs_f64() * 1000.0,
            failed_steps: failed,
            setup_commit,
            forked_from: None,
            past: vec![],
            made_by: opts.made_by.clone(),
            group,
        };
        write_json(&dir.join("meta.json"), &meta).map_err(cleanup)?;
        drop(creating);
        let _ = std::fs::remove_file(dir.join(CREATING_LOCK));
        let _ = std::fs::remove_file(dir.join(PLACED_FILE));
        let mut info = self.info(&name, false).map_err(cleanup)?;
        // Up to the return, so stats show any time spent after the steps.
        meta.total_ms = started.elapsed().as_secs_f64() * 1000.0;
        info.total_ms = meta.total_ms;
        let _ = write_json(&dir.join("meta.json"), &meta);
        self.record_created(&meta);
        Ok(info)
    }

    /// `new --path` run again for a clone it made: the clone named `name`
    /// already at `at` on `branch` is mounted (after a reboot, or if its
    /// folder went) and returned as is. Another clone there is refused.
    fn already_placed(&self, name: &str, at: &Path, branch: Option<&str>) -> Result<Option<CloneInfo>> {
        let Some(owner) = self.placed_at(at) else {
            return Ok(None);
        };
        if owner != name {
            bail!("{} is clone `{owner}` already", at.display());
        }
        let wt = self.mount_inner(name, false)?;
        let on = git::current_branch(&wt);
        if branch.is_some() && on.as_deref() != branch {
            bail!(
                "clone `{name}` at {} is on {}, not {}",
                at.display(),
                on.as_deref().unwrap_or("a detached HEAD"),
                branch.unwrap_or_default()
            );
        }
        Ok(Some(self.info(name, false)?))
    }

    pub(super) fn request_staging(&self, id: &str) -> Result<PathBuf> {
        if id.is_empty()
            || id.len() > 80
            || !id
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        {
            bail!("invalid clone request ID");
        }
        Ok(self.clone_dir(&format!(".reserve-{id}")))
    }

    /// Called under the repo lock. The named slot becomes visible only with
    /// its request marker already in place. Keep the marker with the clone so
    /// late cancellation still works after metadata and stdout are written.
    ///
    /// The returned lock marks the slot as being created: hold it until
    /// `meta.json` is written, so `gc` leaves the slot alone (see
    /// [`Clove::clone_in_progress`]).
    pub(crate) fn reserve_clone(&self, name: &str, request_id: Option<&str>) -> Result<FileLock> {
        let dir = self.clone_dir(name);
        std::fs::create_dir_all(self.state.join("clones"))?;
        let Some(id) = request_id else {
            std::fs::create_dir(&dir)?;
            return FileLock::acquire(&dir.join(CREATING_LOCK));
        };
        match dir.symlink_metadata() {
            Ok(_) => bail!("clone `{name}` already exists"),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
        let staging = self.request_staging(id)?;
        std::fs::create_dir(&staging)?;
        let result = FileLock::acquire(&staging.join(CREATING_LOCK)).and_then(|lock| {
            std::fs::write(staging.join(".request"), id)?;
            std::fs::rename(&staging, &dir)?;
            Ok(lock)
        });
        if result.is_err() {
            let _ = std::fs::remove_dir_all(&staging);
        }
        result.with_context(|| format!("publish {}", dir.display()))
    }

    /// A `clove new` or `fork` is still making this clone: its creator holds
    /// the slot's lock until `meta.json` is written. A creator that died
    /// released it, so its leftovers are fair game.
    pub(crate) fn clone_in_progress(&self, name: &str) -> bool {
        let path = self.clone_dir(name).join(CREATING_LOCK);
        path.exists() && FileLock::try_acquire_existing(&path).is_err()
    }

    fn checkout(&self, wt: &Path, branch: Option<&str>, base: &str, golden: &str) -> Result<()> {
        let new_branch = branch.filter(|b| {
            !git::ref_exists(wt, &format!("refs/heads/{b}"))
                && !git::ref_exists(wt, &format!("refs/remotes/origin/{b}"))
        });
        // The image is the golden worktree, detached at its commit, with an
        // index that matches it. When the base is that commit, files and index
        // are already right and only HEAD has to move: no `git switch`, which
        // stats every file of the fresh volume first (~0.7 s in a big repo).
        // A post-checkout hook (husky, LFS) only runs under `git switch`.
        if git::commit_of(wt, base).as_deref() == Some(golden)
            && git::head_commit(wt).ok().as_deref() == Some(golden)
            && !git::has_hook(wt, "post-checkout")
        {
            match (branch, new_branch) {
                (None, _) => return Ok(()),
                (Some(_), Some(b)) => {
                    // --no-track: a feature branch must not push to its base by accident.
                    git::run_ok(wt, &["branch", "--no-track", b, golden])?;
                    // The reflog line `git switch` writes, so `git checkout -` works the same.
                    let why = format!("checkout: moving from {golden} to {b}");
                    return git::run_ok(
                        wt,
                        &["symbolic-ref", "-m", &why, "HEAD", &format!("refs/heads/{b}")],
                    );
                }
                _ => {}
            }
        }
        // Otherwise git does the work, preloading the index from threads: on a
        // just-mounted volume that is ~3x faster than one stat at a time.
        let switch = |args: &[&str]| {
            let mut all = vec!["-c", "core.preloadIndex=true", "switch", "--quiet"];
            all.extend(args);
            git::run_ok(wt, &all)
        };
        match (branch, new_branch) {
            (None, _) => switch(&["--detach", base]),
            (Some(b), None) if git::ref_exists(wt, &format!("refs/heads/{b}")) => switch(&[b]),
            (Some(b), None) => switch(&["--track", &format!("origin/{b}")]),
            // --no-track: a feature branch must not push to its base by accident.
            (Some(b), Some(_)) => switch(&["--no-track", "-c", b, base]),
        }
    }
}

/// Inside a clone's state dir: locked by the process creating the clone.
pub(crate) const CREATING_LOCK: &str = "creating.lock";
