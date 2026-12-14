//! `deinit --all`: stop using clove on a repo in one go. Removes every clone
//! (teardown first, as `rm` does), empties the repo's trash, then deinits.
//! The repo's own checkout, its branches and `.clove.toml` stay as they are.

use super::mount::stop_daemons;
use super::remove::RemoveOptions;
use super::teardown::Teardown;
use crate::backend;
use crate::events::{Event, Reporter, timed};
use crate::git;
use crate::repo::Clove;
use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};

/// One clone as `deinit --all` would find it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeinitClone {
    pub name: String,
    pub branch: Option<String>,
    /// Uncommitted changes; None when git couldn't say.
    pub dirty: Option<bool>,
    /// Commits on no remote and not in the base; None when git couldn't say.
    pub unpushed: Option<u32>,
    /// Processes using it.
    #[serde(default)]
    pub users: Vec<String>,
}

impl DeinitClone {
    /// Work that only exists in this clone, or that git couldn't rule out.
    pub fn at_risk(&self) -> bool {
        self.dirty != Some(false) || self.unpushed != Some(0)
    }

    /// Why it needs `--force`, as one line; None when it doesn't.
    pub fn risk(&self) -> Option<String> {
        let mut why = vec![];
        match self.dirty {
            Some(true) => why.push("uncommitted changes".to_string()),
            None => why.push("couldn't check for uncommitted changes".to_string()),
            Some(false) => {}
        }
        match self.unpushed {
            Some(0) => {}
            Some(n) => why.push(format!("{n} unpushed commit{}", if n == 1 { "" } else { "s" })),
            None => why.push("couldn't check for unpushed commits".to_string()),
        }
        if !self.users.is_empty() {
            why.push(format!("in use by {}", self.users.join(", ")));
        }
        (!why.is_empty()).then(|| why.join("; "))
    }
}

/// What `deinit --all` would remove, worked out before anything changes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeinitPlan {
    pub repo: String,
    pub root: std::path::PathBuf,
    /// In removal order: forks before their parents.
    pub clones: Vec<DeinitClone>,
    /// Entries in this repo's trash.
    pub trash: usize,
    /// What this repo's clove state takes on disk, all of it freed.
    pub bytes: u64,
}

impl DeinitPlan {
    /// The clones that need `--force`.
    pub fn needs_force(&self) -> Vec<&DeinitClone> {
        self.clones
            .iter()
            .filter(|c| c.at_risk() || !c.users.is_empty())
            .collect()
    }
}

/// What `deinit --all` did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeinitAll {
    /// The repo's name, as plain `deinit --json` prints it.
    pub deinit: String,
    pub removed: Vec<String>,
    /// Trash entries deleted, those of the clones just removed not counted.
    pub trash_emptied: usize,
    pub freed_bytes: u64,
}

impl Clove {
    /// What [`Clove::deinit_all`] would remove, and which clones hold work
    /// that would be lost. Mounts an unmounted clone to look inside, as `rm` does.
    pub fn deinit_plan(&self) -> Result<DeinitPlan> {
        let mut plan = self.deinit_clones()?;
        plan.bytes = self.disk_usage().total_bytes;
        Ok(plan)
    }

    fn deinit_clones(&self) -> Result<DeinitPlan> {
        self.require_record()?;
        let store = self.store()?;
        let names = self.clone_names()?;
        let order = crate::lineage::removal_order(&self.list(false)?, &names, |_, _| Ok(true))?;
        let mut clones = vec![];
        let mut mounts = vec![];
        for name in order {
            let Some(meta) = self.clone_meta(&name)? else {
                continue;
            };
            let attached = store.clone_attached(&self.layout(), &name, &meta.mount);
            let (dirty, unpushed) = self.work_in(&name, &meta);
            if attached {
                stop_daemons(&meta.path, &meta.mount);
                mounts.push((clones.len(), meta.mount.clone()));
            }
            clones.push(DeinitClone {
                branch: git::current_branch(&meta.path).or(meta.branch.clone()),
                name,
                dirty,
                unpushed,
                users: vec![],
            });
        }
        // One scan of every process's open files for all of them.
        let paths: Vec<_> = mounts.iter().map(|(_, m)| m.clone()).collect();
        for ((i, _), users) in mounts.iter().zip(backend::users_of(&paths)) {
            let mut names: Vec<String> = users.iter().map(backend::describe).collect();
            names.sort();
            names.dedup();
            clones[*i].users = names;
        }
        Ok(DeinitPlan {
            repo: self.name.clone(),
            root: self.root.clone(),
            clones,
            trash: self.trash_entries().len(),
            bytes: 0,
        })
    }

    /// Uncommitted changes and unpushed commits; None for what git couldn't say.
    fn work_in(&self, name: &str, meta: &crate::CloneMeta) -> (Option<bool>, Option<u32>) {
        if self.require_clean_clone(name).is_ok() {
            return (Some(false), self.unpushed(meta));
        }
        let dirty = (|| -> Result<bool> {
            if !meta.path.join(".git").exists() {
                bail!("not mounted");
            }
            git::holds_work(&meta.path)
        })()
        .ok();
        (dirty.filter(|d| *d), self.unpushed(meta))
    }

    fn unpushed(&self, meta: &crate::CloneMeta) -> Option<u32> {
        git::out(
            &meta.path,
            &["rev-list", "--count", "HEAD", "--not", "--remotes", &meta.base],
        )
        .ok()?
        .trim()
        .parse()
        .ok()
    }

    /// Removes every clone, empties the trash and deinits. Refuses, before
    /// removing anything, while a clone has uncommitted changes, unpushed
    /// commits or processes using it, unless `force`: then uncommitted
    /// changes are deleted for good, commits stay on their branches, and
    /// busy volumes are unmounted from under their processes.
    pub fn deinit_all(&self, force: bool, r: &dyn Reporter) -> Result<DeinitAll> {
        let plan = self.deinit_clones()?;
        let risky = plan.needs_force();
        if !force && !risky.is_empty() {
            let n = risky.len();
            let mut msg = format!(
                "{n} clone{} would lose work or {} in use:",
                if n == 1 { "" } else { "s" },
                if n == 1 { "is" } else { "are" }
            );
            for c in &risky {
                msg.push_str(&format!("\n  {}: {}", c.name, c.risk().unwrap_or_default()));
            }
            msg.push_str(
                "\ncommit and push, or stop what uses them; or pass --force: uncommitted changes are deleted \
                 for good, commits stay on their branches",
            );
            bail!(msg);
        }
        let freed_bytes = self.disk_usage().total_bytes;
        let mut t = vec![];
        let inner = |e: Event| {
            if matches!(e, Event::Warn { .. } | Event::Info { .. } | Event::Output { .. }) {
                r.event(e);
            }
        };
        let opts = RemoveOptions {
            force,
            teardown: Teardown::Run,
            purge: true,
            reason: Some("deinit --all".into()),
            ..Default::default()
        };
        let mut removed = vec![];
        for c in &plan.clones {
            timed(r, &mut t, &format!("remove {}", c.name), || {
                self.remove(&c.name, &opts, &inner)
            })?;
            removed.push(c.name.clone());
        }
        let trash_emptied = if plan.trash > 0 {
            timed(r, &mut t, "empty trash", || self.empty_trash(None))?.len()
        } else {
            0
        };
        self.deinit(r)?;
        Ok(DeinitAll {
            deinit: self.name.clone(),
            removed,
            trash_emptied,
            freed_bytes,
        })
    }
}
