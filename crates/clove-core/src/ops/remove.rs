//! `rm`: removal now, deferred until nothing uses the clone, or the
//! rollback of a canceled `new`. Every removal runs the teardown commands
//! first, then unmounts and moves the clone to the trash (or deletes it).

use super::mount::stop_daemons;
use super::registration::{drop_admin_registration, remove_reservation_dir};
use super::teardown::Teardown;
use crate::backend;
use crate::events::{Event, Reporter, timed};
use crate::git;
use crate::repo::{Clove, read_json, sanitize_name, write_json};
use crate::util::{FileLock, now_unix};
use anyhow::{Context, Result, bail};
use serde::Serialize;
use std::path::Path;

/// What `remove_or_defer` did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case", tag = "result", content = "users")]
pub enum Removal {
    Removed,
    /// Something still uses the clone (named here); it is marked and goes as
    /// soon as nothing does.
    WhenFree(Vec<String>),
}

#[derive(Debug, Clone, Default)]
pub struct RemoveOptions {
    /// Remove even with uncommitted changes, and force-unmount busy volumes.
    pub force: bool,
    /// Also delete the branch: `-D` when its tip is in the base or
    /// `branch_merged`, else `-d`, which keeps a branch with unmerged commits.
    pub delete_branch: bool,
    /// The caller proved nothing on the branch is missing from the base (a
    /// squash-merged PR), so `-D` is safe where `-d` would refuse.
    pub branch_merged: bool,
    /// Plain worktrees only: lift a `git worktree lock` to remove it.
    pub unlock: bool,
    /// Who asked, and why, for the removal history.
    pub by: crate::history::By,
    pub reason: Option<String>,
    pub teardown: Teardown,
    /// Delete for good instead of moving to the trash.
    pub purge: bool,
    /// Unmount even while something uses the clone, without `force`'s
    /// leave to lose uncommitted changes.
    pub force_unmount: bool,
}

impl Clove {
    /// Refuses a clone with uncommitted changes, or one it cannot inspect
    /// (see [`Clove::require_clean_clone`]), unless `force`.
    pub fn remove(&self, name: &str, opts: &RemoveOptions, r: &dyn Reporter) -> Result<()> {
        self.ensure_removable(name, opts)?;
        self.remove_with_lock(name, opts, r, None)
    }

    /// The one check every removal without `force` goes through.
    fn ensure_removable(&self, name: &str, opts: &RemoveOptions) -> Result<()> {
        if opts.force {
            return Ok(());
        }
        self.require_clean(name, opts.purge)
    }

    fn remove_with_lock(
        &self,
        name: &str,
        opts: &RemoveOptions,
        r: &dyn Reporter,
        lock: Option<FileLock>,
    ) -> Result<()> {
        let meta = self.clone_meta(name)?.ok_or_else(|| self.no_clone(name))?;
        self.teardown_for_removal(name, opts.teardown, r)?;
        let mut timings = vec![];
        let store = self.store()?;
        let branch = git::current_branch(&meta.path).or(meta.branch.clone());
        let head = git::out(&meta.path, &["rev-parse", "HEAD"])
            .or_else(|_| {
                git::out(
                    &self.root,
                    &[
                        "rev-parse",
                        &format!("refs/heads/{}", branch.as_deref().unwrap_or("-")),
                    ],
                )
            })
            .ok()
            .map(|h| h.trim().to_string())
            .filter(|h| !h.is_empty());
        stop_daemons(&meta.path, &meta.mount);
        timed(r, &mut timings, "unmount", || {
            store.clone_detach(
                &self.layout(),
                name,
                &meta.mount,
                opts.force || opts.force_unmount,
            )
        })?;
        let lock = match lock {
            Some(lock) => lock,
            None => self.lock_reporting(r)?,
        };
        let trash = !opts.purge && self.trash_enabled();
        let label = if trash { "move to trash" } else { "delete image" };
        let trashed = timed(r, &mut timings, label, || {
            if trash {
                let input = crate::trash::TrashEntryInput {
                    branch: branch.clone(),
                    head: head.clone(),
                    by: opts.by,
                    reason: opts.reason.clone(),
                };
                return self.move_to_trash(&meta, input).map(Some);
            }
            drop_admin_registration(&self.clone_admin(name), &meta.path)?;
            self.forget_checkpoints(name);
            store.clone_delete(&self.layout(), name, &meta.mount)?;
            std::fs::remove_dir_all(self.clone_dir(name))?;
            let _ = std::fs::remove_dir(&meta.mount);
            Ok(None)
        })?;
        let mut branch_deleted = false;
        if opts.delete_branch
            && let Some(b) = &branch
        {
            // A branch whose tip is already in its base loses nothing; `-d` would
            // still refuse when the main checkout's branch is behind that base.
            // `force` is about uncommitted changes, never about unmerged commits.
            let merged = git::ok(&self.root, &["merge-base", "--is-ancestor", b, &meta.base]);
            let flag = if merged || opts.branch_merged { "-D" } else { "-d" };
            match git::run_ok(&self.root, &["branch", flag, b]) {
                Ok(_) => branch_deleted = true,
                Err(e) => r.event(Event::Warn {
                    message: kept_branch(b, &meta.base, &e),
                }),
            }
        }
        if branch_deleted && let Some(id) = &trashed {
            self.set_branch_deleted(id);
        }
        let pr = self
            .prune_cache()
            .and_then(|c| c.checks.into_iter().find(|k| k.clone == name))
            .and_then(|k| k.pr)
            .map(|p| crate::Pr { attention: None, ..p });
        self.record_removal(crate::history::Removed {
            at: 0,
            kind: crate::history::Kind::Clone,
            name: name.to_string(),
            path: meta.path.clone(),
            branch,
            head,
            by: opts.by,
            reason: opts.reason.clone(),
            branch_deleted,
            trash: trashed.clone(),
            pr,
            made_by: meta.made_by.clone(),
        });
        drop(lock);
        if trashed.is_some() {
            for p in self.expire_trash() {
                r.event(Event::Info {
                    message: format!("deleted {} from the trash: {}", p.item.entry.name, p.why.label()),
                });
            }
        }
        Ok(())
    }

    /// Remounts if necessary and requires a successful, clean Git inspection.
    pub fn require_clean_clone(&self, name: &str) -> Result<()> {
        self.require_clean(name, false)
    }

    fn require_clean(&self, name: &str, purge: bool) -> Result<()> {
        let meta = self.clone_meta(name)?.ok_or_else(|| self.no_clone(name))?;
        let dirty = (|| -> Result<bool> {
            if !self.store()?.clone_attached(&self.layout(), name, &meta.mount) {
                self.mount(name)?;
            }
            meta.path.join(".git").symlink_metadata()?;
            let git_dir = git::out(&meta.path, &["rev-parse", "--git-dir"])?;
            if meta.path.join(git_dir).canonicalize()? != self.clone_admin(name).canonicalize()? {
                bail!("Git admin directory does not match the clone registration");
            }
            let top = git::out(&meta.path, &["rev-parse", "--show-toplevel"])?;
            if Path::new(&top).canonicalize()? != meta.path.canonicalize()? {
                bail!("Git checkout root does not match the clone path");
            }
            git::holds_work(&meta.path)
        })()
        .with_context(|| format!("cannot safely inspect the Git checkout for clone `{name}`"))?;
        if dirty {
            let purge_flag = if purge { " --purge" } else { "" };
            let fate = crate::trash::forced_changes_fate(self.config.trash.keep_secs, purge);
            bail!(
                "`{name}` has uncommitted changes; commit them, or `clove rm --force{purge_flag} {name}`: they {fate}"
            );
        }
        Ok(())
    }

    /// Looks up and rolls back a canceled request without trusting a possibly
    /// reused clone name or dropping its branch. The creator must have stopped first.
    pub fn abort_clone_by_request(&self, id: &str, by: crate::history::By, r: &dyn Reporter) -> Result<()> {
        let staging = self.request_staging(id)?;
        let lock = self.lock()?;
        // The process may have stopped before writing or publishing the marker.
        remove_reservation_dir(&staging)?;
        let clones = match std::fs::read_dir(self.state.join("clones")) {
            Ok(clones) => clones,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(e.into()),
        };
        let mut found = None;
        for entry in clones {
            let entry = entry?;
            let name = entry.file_name();
            let Some(name) = name.to_str().filter(|n| sanitize_name(n) == *n) else {
                continue;
            };
            if !entry.file_type()?.is_dir() {
                continue;
            }
            match std::fs::read(entry.path().join(".request")) {
                Ok(marker) if marker == id.as_bytes() => {
                    if found.replace(name.to_string()).is_some() {
                        bail!("ambiguous clone request ID");
                    }
                }
                Ok(_) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(e.into()),
            }
        }
        if let Some(name) = found {
            self.abort_clone_locked(&name, by, r, lock)?;
        }
        Ok(())
    }

    fn abort_clone_locked(
        &self,
        name: &str,
        by: crate::history::By,
        r: &dyn Reporter,
        lock: FileLock,
    ) -> Result<()> {
        if self.clone_meta(name)?.is_some() {
            return self.remove_with_lock(
                name,
                &RemoveOptions {
                    force: true,
                    by,
                    ..Default::default()
                },
                r,
                Some(lock),
            );
        }
        let _lock = lock;

        let (mount, wt) = (self.mount_of(name), self.worktree_of(name));
        let store = self.store()?;
        store.clone_detach(&self.layout(), name, &mount, true)?;
        store.clone_delete(&self.layout(), name, &mount)?;
        drop_admin_registration(&self.clone_admin(name), &wt)?;
        remove_reservation_dir(&self.clone_dir(name))?;
        // A mount directory with unexpected contents must not be removed recursively.
        let _ = std::fs::remove_dir(&mount);
        Ok(())
    }

    /// Removes the clone now if nothing uses it; otherwise marks it to go as
    /// soon as nothing does (see [`Clove::remove_pending`]) and says who holds
    /// it. Uncommitted changes refuse either way, unless `force`.
    pub fn remove_or_defer(&self, name: &str, opts: &RemoveOptions, r: &dyn Reporter) -> Result<Removal> {
        let meta = self.clone_meta(name)?.ok_or_else(|| self.no_clone(name))?;
        // Before the check, which mounts an unmounted clone to inspect it:
        // nothing can be using one that was unmounted.
        let attached = self.store()?.clone_attached(&self.layout(), name, &meta.mount);
        self.ensure_removable(name, opts)?;
        // Before waiting on users: what setup started (a container with the
        // clone bind-mounted) may be what holds it.
        self.teardown_for_removal(name, opts.teardown, r)?;
        let opts = &RemoveOptions {
            teardown: Teardown::Skip,
            ..opts.clone()
        };
        if !opts.force && !opts.force_unmount && attached {
            stop_daemons(&meta.path, &meta.mount);
            let users = backend::users(&meta.mount);
            if !users.is_empty() {
                let pending = serde_json::json!({
                    "delete_branch": opts.delete_branch,
                    "branch_merged": opts.branch_merged,
                    "by": opts.by,
                    "reason": opts.reason,
                    "purge": opts.purge,
                    "asked_at": now_unix(),
                });
                write_json(&self.clone_dir(name).join(PENDING_FILE), &pending)?;
                let mut names: Vec<String> = users.iter().map(backend::describe).collect();
                names.sort();
                names.dedup();
                return Ok(Removal::WhenFree(names));
            }
        }
        self.remove_with_lock(name, opts, r, None)?;
        Ok(Removal::Removed)
    }

    /// Clones marked to go once nothing uses them.
    pub fn pending_removals(&self) -> Vec<String> {
        self.clone_names()
            .unwrap_or_default()
            .into_iter()
            .filter(|n| self.clone_dir(n).join(PENDING_FILE).exists())
            .collect()
    }

    /// Removes the marked clones nothing uses any more. Returns what went and
    /// what failed (a clone that got uncommitted changes since is unmarked
    /// and kept, with the reason).
    pub fn remove_pending(&self, r: &dyn Reporter) -> (Vec<String>, Vec<(String, String)>) {
        let (mut done, mut kept) = (vec![], vec![]);
        for name in self.pending_removals() {
            let Ok(Some(meta)) = self.clone_meta(&name) else {
                continue;
            };
            let marker = self.clone_dir(&name).join(PENDING_FILE);
            let opts = self.pending_options(&name);
            let attached = self
                .store()
                .is_ok_and(|s| s.clone_attached(&self.layout(), &name, &meta.mount));
            if attached {
                // fsmonitor too: git restarts it whenever anyone runs git there.
                stop_daemons(&meta.path, &meta.mount);
                if !backend::users(&meta.mount).is_empty() {
                    continue;
                }
            }
            match self.remove(&name, &opts, r) {
                Ok(()) => done.push(name),
                Err(e) => {
                    let _ = std::fs::remove_file(&marker);
                    kept.push((name, crate::user_message(&e)));
                }
            }
        }
        (done, kept)
    }

    /// How a clone marked to go once free was asked to go.
    fn pending_options(&self, name: &str) -> RemoveOptions {
        let marker = self.clone_dir(name).join(PENDING_FILE);
        let opts: serde_json::Value = read_json(&marker).ok().flatten().unwrap_or_default();
        RemoveOptions {
            delete_branch: opts["delete_branch"].as_bool().unwrap_or(false),
            branch_merged: opts["branch_merged"].as_bool().unwrap_or(false),
            by: serde_json::from_value(opts["by"].clone()).unwrap_or_default(),
            reason: opts["reason"].as_str().map(str::to_string),
            // It ran when the removal was asked.
            teardown: Teardown::Skip,
            purge: opts["purge"].as_bool().unwrap_or(false),
            ..Default::default()
        }
    }

    /// Removes a clone that something holds, unmounting it anyway: a shell
    /// inside is left in a folder that is gone. A clone marked to go once
    /// free goes as asked then; a merged one as cleanup removes it, with its
    /// branch. Uncommitted changes still refuse.
    pub fn force_remove_busy(&self, name: &str, r: &dyn Reporter) -> Result<()> {
        let mut opts = if self.clone_dir(name).join(PENDING_FILE).exists() {
            self.pending_options(name)
        } else {
            self.prune_cache()
                .and_then(|c| {
                    c.checks
                        .into_iter()
                        .find(|m| m.clone == name && m.verdict == crate::Verdict::Prune)
                })
                .map(|m| crate::prune::prune_options(crate::history::By::Prune, &m.reason))
                .unwrap_or_default()
        };
        opts.force_unmount = true;
        self.remove(name, &opts, r)
    }

    /// Who keeps clone `name` busy, described; none when it is unmounted.
    pub fn holders(&self, name: &str) -> Vec<crate::Holder> {
        let Ok(Some(meta)) = self.clone_meta(name) else {
            return vec![];
        };
        if !self
            .store()
            .is_ok_and(|s| s.clone_attached(&self.layout(), name, &meta.mount))
        {
            return vec![];
        }
        crate::procs::holders(&meta.mount, &backend::users(&meta.mount))
    }

    /// Waits for the marked clones to be free and removes them, checking every
    /// few seconds, until none are left or `max` has passed. One waiter per
    /// repo; a second call returns at once.
    pub fn wait_and_remove_pending(&self, max: std::time::Duration, r: &dyn Reporter) -> Result<()> {
        let Ok(_lock) = FileLock::try_acquire(&self.state.join("remove-pending.lock")) else {
            return Ok(());
        };
        let start = std::time::Instant::now();
        // Each check scans every process's open files: back off to a minute.
        let mut wait = std::time::Duration::from_secs(5);
        while !self.pending_removals().is_empty() && start.elapsed() < max {
            self.remove_pending(r);
            std::thread::sleep(wait);
            wait = (wait * 2).min(std::time::Duration::from_secs(60));
        }
        Ok(())
    }

    /// Starts a detached `clove remove-pending` that runs
    /// [`Self::wait_and_remove_pending`], logging to `remove-pending.log`.
    /// It re-runs the current executable, so only the clove binary (CLI or
    /// TUI) may call this; the desktop app waits in-process instead.
    pub fn spawn_pending_waiter(&self) {
        let Ok(exe) = std::env::current_exe() else { return };
        let _ = std::fs::create_dir_all(self.logs_dir());
        let out = std::fs::File::create(self.logs_dir().join("remove-pending.log")).ok();
        use std::os::unix::process::CommandExt;
        let mut cmd = std::process::Command::new(exe);
        cmd.arg("-C")
            .arg(&self.root)
            .arg("remove-pending")
            // Its own cwd must not hold the clone it waits for.
            .current_dir(&self.root)
            .stdin(std::process::Stdio::null())
            .process_group(0);
        // Never the caller's terminal: the TUI owns it.
        let err = out.as_ref().and_then(|o| o.try_clone().ok());
        cmd.stdout(out.map_or_else(std::process::Stdio::null, Into::into));
        cmd.stderr(err.map_or_else(std::process::Stdio::null, Into::into));
        let _ = cmd.spawn();
    }
}

/// Inside a clone's state dir: removal asked while the clone was in use.
pub const PENDING_FILE: &str = "remove-when-free.json";

/// Why `git branch -d` kept a branch. Its "not fully merged" refusal means
/// commits neither in the base nor pushed; anything else keeps git's words.
pub(crate) fn kept_branch(branch: &str, base: &str, e: &anyhow::Error) -> String {
    let e = format!("{e:#}");
    if e.contains("not fully merged") {
        format!("kept branch {branch}: it has unpushed commits not in {base}")
    } else {
        format!("kept branch {branch}: {e}")
    }
}
