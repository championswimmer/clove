//! The trash: a removal moves the clone's storage aside (renames, never a
//! copy), so `clove restore` brings it back as it was, uncommitted and
//! ignored files included, until the entry expires or is emptied.
//!
//! Entry `trash/<id>/` holds `entry.json` and the clone's state folder as
//! `clone/` (with the macOS image and its checkpoints inside). Its git
//! registration moves to `<git common dir>/clove-trash/<id>`, a btrfs
//! subvolume to `<clone root>/.clove-trash/<id>` and its checkpoints to
//! `.clove-trash-checkpoints/<id>`; `refs/clove/trash/<id>` and
//! `refs/clove/trash-checkpoints/<id>/*` keep their commits from git's gc. The state folder moves last both ways: that move
//! commits a trash or a restore, and [`Clove::recover_trash`] finishes or
//! undoes one that was killed around it.

use crate::config::MinFree;
use crate::events::{Event, Reporter};
use crate::git;
use crate::history::By;
use crate::ops::{PENDING_FILE, admin_registration_matches};
use crate::repo::{CloneInfo, CloneMeta, Clove, PastName, read_json, sanitize_name, write_json};
use crate::util::{FileLock, now_unix};
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

const ENTRY: &str = "entry.json";
const CLONE: &str = "clone";

/// What restoring a removed clone needs, written when it goes to the trash.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TrashEntry {
    pub id: String,
    pub name: String,
    /// Its worktree path then.
    pub path: PathBuf,
    pub branch: Option<String>,
    pub head: Option<String>,
    #[serde(default)]
    pub branch_deleted: bool,
    /// Its port slot, given back on restore when still free.
    pub slot: Option<u32>,
    pub at: u64,
    pub by: By,
    pub reason: Option<String>,
    /// Set while a restore is under way: the name it comes back as.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub restoring: Option<String>,
    /// Made with `new --path`: it comes back there, whatever its name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub placed: Option<PathBuf>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct TrashItem {
    #[serde(flatten)]
    pub entry: TrashEntry,
    /// What deleting it frees, its checkpoints included, as last measured;
    /// None until it is.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bytes: Option<u64>,
    /// Checkpoints that come back with it.
    pub checkpoints: u32,
    /// When `clove gc` and the service delete it.
    pub expires_at: u64,
}

/// Why an entry left the trash for good.
#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum PurgeWhy {
    Asked,
    Expired,
    LowDisk,
}

impl PurgeWhy {
    pub fn label(self) -> &'static str {
        match self {
            PurgeWhy::Asked => "emptied",
            PurgeWhy::Expired => "past trash.keep",
            PurgeWhy::LowDisk => "the disk is low",
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Purged {
    #[serde(flatten)]
    pub item: TrashItem,
    pub why: PurgeWhy,
}

#[derive(Debug, Clone, Serialize)]
pub struct Restored {
    /// The trash entry it came from.
    pub id: String,
    pub from: String,
    pub branch_created: bool,
    /// Why it came back detached or unmounted, when it did.
    pub note: Option<String>,
    pub clone: CloneInfo,
}

#[derive(Debug, Clone, Default, Serialize, PartialEq, Eq)]
pub struct TrashSummary {
    pub entries: usize,
    pub bytes: u64,
    /// 0: removals delete at once.
    pub keep_secs: u64,
    /// The disk holding clones is low: the trash gives way, oldest first.
    pub disk_low: bool,
    /// Free space the trash gives way to keep (`trash.min_free`); 0: never.
    pub min_free_bytes: u64,
}

/// What a forced removal does to uncommitted changes, as a predicate ("they
/// ..."), given `trash.keep` (0: the trash is off) and `--purge`.
pub fn forced_changes_fate(keep_secs: u64, purge: bool) -> String {
    if keep_secs == 0 || purge {
        "are deleted with the clone, for good".into()
    } else {
        format!(
            "go to the trash with the clone (restorable for {})",
            crate::util::human_age(keep_secs)
        )
    }
}

fn trash_ref(id: &str) -> String {
    format!("refs/clove/trash/{id}")
}

fn trash_checkpoint_refs(id: &str) -> String {
    format!("refs/clove/trash-checkpoints/{id}/")
}

fn live_checkpoint_refs(name: &str) -> String {
    format!("refs/clove/checkpoints/{name}/")
}

fn valid_id(id: &str) -> bool {
    !id.is_empty() && !id.starts_with('.') && sanitize_name(id) == id
}

/// Free space wanted on a disk of `total` bytes: `trash.min_free`, else
/// 10% of the disk, capped at 50 GiB.
pub(crate) fn space_wanted(total: u64, min_free: Option<MinFree>) -> u64 {
    match min_free {
        None => (total / 10).min(50 << 30),
        Some(MinFree::Bytes(b)) => b,
        Some(MinFree::Percent(p)) => (u128::from(total) * u128::from(p) / 100) as u64,
    }
}

/// Oldest first, the entries to delete so `deficit` bytes come back. An
/// entry whose size is unknown counts as freeing nothing.
pub(crate) fn pressure_victims(oldest_first: &[TrashItem], deficit: u64) -> Vec<String> {
    let mut freed = 0;
    let mut out = vec![];
    for it in oldest_first {
        if freed >= deficit {
            break;
        }
        freed += it.bytes.unwrap_or(0);
        out.push(it.entry.id.clone());
    }
    out
}

impl Clove {
    pub fn trash_enabled(&self) -> bool {
        self.config.trash.keep_secs > 0
    }

    fn trash_admin(&self, id: &str) -> PathBuf {
        self.common_dir.join("clove-trash").join(id)
    }

    fn trash_dir_of(&self, id: &str) -> PathBuf {
        self.layout().trash_entry(id)
    }

    /// Whether entry `id` still holds a clone.
    pub fn in_trash(&self, id: &str) -> bool {
        valid_id(id) && self.trash_dir_of(id).join(CLONE).is_dir()
    }

    fn entries(&self) -> Vec<TrashEntry> {
        let Ok(rd) = std::fs::read_dir(self.layout().trash_dir()) else {
            return vec![];
        };
        let mut v: Vec<TrashEntry> = rd
            .flatten()
            .filter_map(|e| read_json::<TrashEntry>(&e.path().join(ENTRY)).ok().flatten())
            .filter(|e| valid_id(&e.id) && self.in_trash(&e.id) && e.restoring.is_none())
            .collect();
        v.sort_by(|a, b| b.at.cmp(&a.at).then_with(|| b.id.cmp(&a.id)));
        v
    }

    /// The entry with its last measured size: measures nothing.
    fn item(&self, entry: TrashEntry) -> TrashItem {
        TrashItem {
            expires_at: entry.at + self.config.trash.keep_secs,
            bytes: self.last_trash_bytes(&entry.id).0,
            checkpoints: crate::checkpoint::count_in(
                &self.trash_dir_of(&entry.id).join(CLONE).join("checkpoints"),
            ),
            entry,
        }
    }

    /// The entries of [`Self::trash`] without their sizes.
    pub fn trash_entries(&self) -> Vec<TrashEntry> {
        self.entries()
    }

    /// Removed clones that can come back, newest first, with their last
    /// measured sizes. Those missing or out of date are measured in the
    /// background.
    pub fn trash(&self) -> Vec<TrashItem> {
        let entries = self.entries();
        if entries.iter().any(|e| self.last_trash_bytes(&e.id).1) {
            self.measure_due_in_background();
        }
        entries.into_iter().map(|e| self.item(e)).collect()
    }

    pub fn trash_summary(&self) -> TrashSummary {
        let items = self.trash();
        TrashSummary {
            entries: items.len(),
            bytes: items.iter().filter_map(|i| i.bytes).sum(),
            keep_secs: self.config.trash.keep_secs,
            disk_low: self.space_deficit() > 0,
            min_free_bytes: self
                .trash_disks()
                .into_iter()
                .map(|(_, total)| space_wanted(total, self.config.trash.min_free))
                .max()
                .unwrap_or(0),
        }
    }

    /// The entry `query` names: its id, else the newest one of a clone with
    /// that name or branch.
    pub fn find_trashed(&self, query: &str) -> Result<TrashEntry> {
        let all = self.entries();
        let s = sanitize_name(query);
        all.iter()
            .find(|e| e.id == query)
            .or_else(|| all.iter().find(|e| e.name == query || e.name == s))
            .or_else(|| all.iter().find(|e| e.branch.as_deref() == Some(query)))
            .cloned()
            .with_context(|| match all.len() {
                0 => format!("nothing named `{query}` in the trash: it is empty"),
                _ => format!(
                    "nothing named `{query}` in the trash (`clove trash` lists {})",
                    all.iter().map(|e| e.name.as_str()).collect::<Vec<_>>().join(", ")
                ),
            })
    }

    fn new_trash_id(&self, name: &str) -> String {
        let at = now_unix();
        let mut id = format!("{name}-{at}");
        let mut n = 2;
        while self.trash_dir_of(&id).exists() {
            id = format!("{name}-{at}-{n}");
            n += 1;
        }
        id
    }

    /// Moves a detached clone into the trash. Called under the repo lock;
    /// on error what moved goes back and the clone stays as it was.
    pub(crate) fn move_to_trash(&self, meta: &CloneMeta, entry: TrashEntryInput) -> Result<String> {
        let name = &meta.name;
        let id = self.new_trash_id(name);
        let dir = self.trash_dir_of(&id);
        std::fs::create_dir_all(&dir)?;
        let e = TrashEntry {
            id: id.clone(),
            name: name.clone(),
            path: meta.path.clone(),
            branch: entry.branch,
            head: entry.head,
            branch_deleted: false,
            slot: self.saved_slot(name),
            at: now_unix(),
            by: entry.by,
            reason: entry.reason,
            restoring: None,
            placed: meta.placed(self).then(|| meta.mount.clone()),
        };
        write_json(&dir.join(ENTRY), &e)?;
        if let Some(h) = &e.head {
            let _ = git::run_ok(&self.root, &["update-ref", &trash_ref(&id), h]);
        }
        // A restored clone must not be removed again by an old "when free" mark.
        let _ = std::fs::remove_file(self.clone_dir(name).join(PENDING_FILE));
        if let Err(err) = self.pieces_to_trash(&e, name) {
            return match self.pieces_to_live(&e, name).and_then(|()| self.drop_entry(&e)) {
                Ok(()) => Err(err.context(format!("move `{name}` to the trash (it is unchanged)"))),
                Err(u) => Err(err.context(format!(
                    "move `{name}` to the trash failed halfway ({u:#}); `clove gc --apply` puts it back"
                ))),
            };
        }
        let _ = std::fs::remove_dir(&meta.mount);
        self.seed_trash_size(&id);
        Ok(id)
    }

    /// Git registration, then storage (the clone's, then its checkpoints'),
    /// then the state folder (the commit). Each step checks what is where, so
    /// it can resume or undo.
    fn pieces_to_trash(&self, e: &TrashEntry, live: &str) -> Result<()> {
        let (l, store) = (self.layout(), self.store()?);
        let dir = self.trash_dir_of(&e.id);
        let (la, ta) = (self.clone_admin(live), self.trash_admin(&e.id));
        let (mount, wt) = self.entry_place(e, live);
        if !ta.exists() && (admin_registration_matches(&la, &wt) || admin_registration_matches(&la, &e.path))
        {
            std::fs::create_dir_all(ta.parent().context("trash admin dir")?)?;
            std::fs::rename(&la, &ta).context("move the git registration to the trash")?;
        }
        if !store.trash_holds(&l, &e.id) && store.clone_attached(&l, live, &mount) {
            store.clone_trash(&l, &mount, &e.id)?;
        }
        store.checkpoints_trash(&l, live, &e.id)?;
        self.move_refs(&live_checkpoint_refs(live), &trash_checkpoint_refs(&e.id));
        if self.clone_dir(live).is_dir() && !dir.join(CLONE).exists() {
            std::fs::rename(self.clone_dir(live), dir.join(CLONE))
                .context("move the clone's state folder to the trash")?;
        }
        Ok(())
    }

    /// The reverse of [`Self::pieces_to_trash`], as clone `live`.
    fn pieces_to_live(&self, e: &TrashEntry, live: &str) -> Result<()> {
        let (l, store) = (self.layout(), self.store()?);
        let dir = self.trash_dir_of(&e.id);
        let (mount, wt) = self.entry_place(e, live);
        if store.trash_holds(&l, &e.id) {
            store.clone_untrash(&l, &e.id, &mount)?;
        }
        store.checkpoints_untrash(&l, &e.id, live)?;
        self.move_refs(&trash_checkpoint_refs(&e.id), &live_checkpoint_refs(live));
        let (ta, la) = (self.trash_admin(&e.id), self.clone_admin(live));
        if ta.is_dir() && !la.exists() {
            std::fs::create_dir_all(self.common_dir.join("worktrees"))?;
            std::fs::rename(&ta, &la).context("move the git registration back")?;
        }
        if la.is_dir() {
            std::fs::write(la.join("gitdir"), format!("{}\n", wt.join(".git").display()))?;
        }
        if dir.join(CLONE).is_dir() && !self.clone_dir(live).exists() {
            std::fs::create_dir_all(self.layout().clones_dir())?;
            std::fs::rename(dir.join(CLONE), self.clone_dir(live))
                .context("move the clone's state folder back")?;
        }
        Ok(())
    }

    /// Moves every ref under prefix `from` to the same name under `to`. Best
    /// effort: these refs only keep commits from git's gc.
    fn move_refs(&self, from: &str, to: &str) {
        let Ok(out) = git::out(
            &self.root,
            &["for-each-ref", "--format=%(refname) %(objectname)", from],
        ) else {
            return;
        };
        for l in out.lines() {
            let Some((r, oid)) = l.split_once(' ') else {
                continue;
            };
            let Some(rest) = r.strip_prefix(from) else {
                continue;
            };
            if git::run_ok(&self.root, &["update-ref", &format!("{to}{rest}"), oid]).is_ok() {
                let _ = git::run_ok(&self.root, &["update-ref", "-d", r]);
            }
        }
    }

    fn drop_refs(&self, prefix: &str) {
        let Ok(out) = git::out(&self.root, &["for-each-ref", "--format=%(refname)", prefix]) else {
            return;
        };
        for r in out.lines() {
            let _ = git::run_ok(&self.root, &["update-ref", "-d", r]);
        }
    }

    /// Forgets an entry whose clone is no longer in it.
    fn drop_entry(&self, e: &TrashEntry) -> Result<()> {
        let dir = self.trash_dir_of(&e.id);
        if dir.join(CLONE).exists() {
            bail!("trash entry {} still holds its clone", e.id);
        }
        let _ = git::run_ok(&self.root, &["update-ref", "-d", &trash_ref(&e.id)]);
        match std::fs::remove_dir_all(&dir) {
            Err(err) if err.kind() != std::io::ErrorKind::NotFound => Err(err.into()),
            _ => Ok(()),
        }
    }

    pub(crate) fn set_branch_deleted(&self, id: &str) {
        let path = self.trash_dir_of(id).join(ENTRY);
        if let Ok(Some(mut e)) = read_json::<TrashEntry>(&path) {
            e.branch_deleted = true;
            let _ = write_json(&path, &e);
        }
    }

    /// Where entry `e` lives as clone `live`: its mount and worktree.
    fn entry_place(&self, e: &TrashEntry, live: &str) -> (PathBuf, PathBuf) {
        match &e.placed {
            Some(at) => (at.clone(), at.clone()),
            None => (
                self.clone_mount(live),
                self.worktree_for(live, e.path == self.clone_mount(&e.name)),
            ),
        }
    }

    /// Why `e` can't come back as `name` now, if it can't.
    fn taken(&self, e: &TrashEntry, name: &str) -> Option<String> {
        if self.clone_meta(name).ok().flatten().is_some() || self.clone_dir(name).exists() {
            return Some(format!("a clone named `{name}` exists"));
        }
        if self.clone_admin(name).exists() {
            return Some(format!("git worktree registration `clove-{name}` exists"));
        }
        let (mount, _) = self.entry_place(e, name);
        if std::fs::read_dir(&mount).is_ok_and(|mut d| d.next().is_some()) {
            return Some(format!("{} is not empty", mount.display()));
        }
        if e.placed.is_some()
            && let Some(other) = self.placed_at(&mount)
        {
            return Some(format!("{} is clone `{other}` now", mount.display()));
        }
        None
    }

    /// Brings a trashed clone back at its path (or as `as_name`), files as
    /// they were, registered with git again, its branch recreated if it was
    /// deleted. Refuses when the name is taken now.
    pub fn restore(&self, query: &str, as_name: Option<&str>, r: &dyn Reporter) -> Result<Restored> {
        let started = std::time::Instant::now();
        let lock = self.lock()?;
        self.recover_trash(true);
        let e = self.find_trashed(query)?;
        let target = match as_name {
            Some(n) => {
                let s = sanitize_name(n);
                if s.is_empty() {
                    bail!("`{n}` can't be a clone name: use letters, digits, `.`, `_` and `-`");
                }
                s
            }
            None => e.name.clone(),
        };
        if let Some(why) = self.taken(&e, &target) {
            bail!(
                "can't restore `{}` as `{target}`: {why}; `clove restore {} --as <new-name>` brings it back under another name",
                e.name,
                e.id
            );
        }
        let admin_head = std::fs::read_to_string(self.trash_admin(&e.id).join("HEAD")).unwrap_or_default();
        let branch = admin_head
            .trim()
            .strip_prefix("ref: refs/heads/")
            .map(str::to_string)
            .or_else(|| e.branch.clone().filter(|_| admin_head.trim().is_empty()));
        let mut branch_created = false;
        let mut detach: Option<String> = None;
        if let (Some(b), Some(h)) = (&branch, &e.head) {
            let rf = format!("refs/heads/{b}");
            if !git::ref_exists(&self.root, &rf) {
                git::run_ok(&self.root, &["branch", b, h]).with_context(|| format!("recreate branch {b}"))?;
                branch_created = true;
            } else if let Some(wt) = self.checked_out_in(b) {
                detach = Some(format!("{b} is checked out in {}", wt.display()));
            } else if git::commit_of(&self.root, &rf).as_deref() != Some(h.as_str()) {
                detach = Some(format!("{b} moved since"));
            }
        }

        let mut restoring = e.clone();
        restoring.restoring = Some(target.clone());
        write_json(&self.trash_dir_of(&e.id).join(ENTRY), &restoring)?;
        if let Err(err) = self.pieces_to_live(&e, &target) {
            let undone = self.pieces_to_trash(&e, &target);
            let _ = write_json(&self.trash_dir_of(&e.id).join(ENTRY), &e);
            if branch_created && let Some(b) = &branch {
                let _ = git::run_ok(&self.root, &["branch", "-D", b]);
            }
            return Err(match undone {
                Ok(()) => err.context(format!("restore `{}` (it is still in the trash)", e.name)),
                Err(u) => err.context(format!(
                    "restore `{}` failed halfway ({u:#}); `clove gc --apply` puts it back in the trash",
                    e.name
                )),
            });
        }
        self.finish_restore(&e, &target)?;
        let mut note = None;
        if let (Some(why), Some(h)) = (&detach, &e.head) {
            let admin = self.clone_admin(&target);
            std::fs::write(admin.join("HEAD"), format!("{h}\n"))?;
            let b = branch.as_deref().unwrap_or_default();
            note = Some(format!(
                "{why}, so it came back detached at {}; `git switch {b}` to go back on the branch",
                &h[..h.len().min(12)]
            ));
        }
        drop(lock);

        match self.mount_inner(&target, false) {
            Ok(wt) => {
                let admin = self.clone_admin(&target);
                if admin.is_dir() {
                    crate::rename::link_admin(&admin, &wt, &target)?;
                }
            }
            Err(err) => {
                note = Some(format!(
                    "restored but not mounted ({err:#}); `clove mount {target}` mounts it"
                ))
            }
        }
        if let Some(n) = &note {
            r.event(Event::Warn { message: n.clone() });
        }
        let clone = self.info(&target, false)?;
        self.record_operation("restore", started, None);
        Ok(Restored {
            id: e.id.clone(),
            from: e.name.clone(),
            branch_created,
            note,
            clone,
        })
    }

    /// After the state folder came back as `target`: its record names it
    /// there, its old port slot if still free, and the entry goes.
    fn finish_restore(&self, e: &TrashEntry, target: &str) -> Result<()> {
        let meta_path = self.clone_dir(target).join("meta.json");
        if let Some(mut m) = read_json::<CloneMeta>(&meta_path)? {
            if m.name != target {
                m.past.push(PastName {
                    name: m.name.clone(),
                    dir: m.mount.clone(),
                    branch: m.branch.clone(),
                });
            }
            m.name = target.to_string();
            (m.mount, m.path) = self.entry_place(e, target);
            write_json(&meta_path, &m)?;
        }
        self.checkpoints_name(target);
        if let Some(slot) = self.saved_slot(target) {
            let _slots = FileLock::acquire(&self.state.join("slots.lock"))?;
            let taken = self
                .clone_names()?
                .into_iter()
                .filter(|n| n != target)
                .any(|n| self.saved_slot(&n) == Some(slot));
            if taken {
                let _ = std::fs::remove_file(self.clone_dir(target).join("slot"));
            }
        }
        self.drop_entry(e)
    }

    /// The worktree (other than clones in the trash) that has `branch` checked out.
    fn checked_out_in(&self, branch: &str) -> Option<PathBuf> {
        let out = git::out(&self.root, &["worktree", "list", "--porcelain"]).ok()?;
        let want = format!("branch refs/heads/{branch}");
        let mut path = None;
        for l in out.lines() {
            if let Some(p) = l.strip_prefix("worktree ") {
                path = Some(PathBuf::from(p));
            } else if l == want {
                return path;
            }
        }
        None
    }

    /// Deletes one entry for good: only what lives in its trash places.
    fn purge_locked(&self, id: &str) -> Result<()> {
        let started = std::time::Instant::now();
        if !valid_id(id) {
            bail!("bad trash entry id {id:?}");
        }
        let dir = self.trash_dir_of(id);
        if read_json::<TrashEntry>(&dir.join(ENTRY))?.is_none() {
            bail!("no trash entry {id}");
        }
        self.store()?.trash_delete(&self.layout(), id)?;
        match std::fs::remove_dir_all(self.trash_admin(id)) {
            Err(err) if err.kind() != std::io::ErrorKind::NotFound => return Err(err.into()),
            _ => {}
        }
        let _ = std::fs::remove_dir(self.common_dir.join("clove-trash"));
        let _ = git::run_ok(&self.root, &["update-ref", "-d", &trash_ref(id)]);
        self.drop_refs(&trash_checkpoint_refs(id));
        std::fs::remove_dir_all(&dir).with_context(|| format!("delete {}", dir.display()))?;
        self.record_operation("purge", started, None);
        Ok(())
    }

    /// Deletes the entries `queries` name (ids or clone names).
    pub fn purge_trash(&self, queries: &[String]) -> Result<Vec<TrashItem>> {
        let _lock = self.lock()?;
        let mut out = vec![];
        for q in queries {
            let item = self.item(self.find_trashed(q)?);
            self.purge_locked(&item.entry.id)?;
            out.push(item);
        }
        Ok(out)
    }

    /// Deletes every entry, or those removed more than `older_than` seconds ago.
    pub fn empty_trash(&self, older_than: Option<u64>) -> Result<Vec<TrashItem>> {
        let _lock = self.lock()?;
        let now = now_unix();
        let mut out = vec![];
        for e in self.entries() {
            if older_than.is_some_and(|age| now.saturating_sub(e.at) < age) {
                continue;
            }
            let item = self.item(e);
            self.purge_locked(&item.entry.id)?;
            out.push(item);
        }
        Ok(out)
    }

    /// (free, total) of the disks that hold the trash.
    fn trash_disks(&self) -> Vec<(u64, u64)> {
        let mut paths = vec![self.state.clone()];
        if self.shared_volume() {
            paths.push(self.clone_root());
        }
        paths.iter().filter_map(|p| crate::util::disk_space(p)).collect()
    }

    /// Bytes short of [`space_wanted`] on the disks that hold the trash.
    /// Tests turn it off: the host's free space would decide them.
    fn space_deficit(&self) -> u64 {
        if cfg!(test) || std::env::var_os("CLOVE_NO_DISK_PRESSURE").is_some() {
            return 0;
        }
        self.trash_disks()
            .into_iter()
            .map(|(free, total)| space_wanted(total, self.config.trash.min_free).saturating_sub(free))
            .max()
            .unwrap_or(0)
    }

    /// What [`Self::expire_trash`] would delete now: entries past `trash.keep`,
    /// then the oldest ones while the disk is low.
    /// It goes by last measured sizes and measures none: an entry not yet
    /// measured counts as freeing nothing.
    pub fn trash_due(&self) -> Vec<Purged> {
        let now = now_unix();
        let keep = self.config.trash.keep_secs;
        let mut entries = self.entries();
        entries.reverse();
        let (old, young): (Vec<TrashEntry>, Vec<TrashEntry>) =
            entries.into_iter().partition(|e| now >= e.at + keep);
        let mut out: Vec<Purged> = old
            .into_iter()
            .map(|e| Purged {
                item: self.item(e),
                why: PurgeWhy::Expired,
            })
            .collect();
        let freed: u64 = out.iter().filter_map(|p| p.item.bytes).sum();
        let deficit = self.space_deficit().saturating_sub(freed);
        if deficit > 0 {
            let young: Vec<TrashItem> = young.into_iter().map(|e| self.item(e)).collect();
            let victims = pressure_victims(&young, deficit);
            out.extend(
                young
                    .into_iter()
                    .filter(|i| victims.contains(&i.entry.id))
                    .map(|item| Purged {
                        item,
                        why: PurgeWhy::LowDisk,
                    }),
            );
        }
        out
    }

    /// Deletes what [`Self::trash_due`] names. Run by removals, `clove gc`
    /// and the service's tick.
    pub fn expire_trash(&self) -> Vec<Purged> {
        if self.trash_due().is_empty() {
            return vec![];
        }
        let Ok(_lock) = self.lock() else { return vec![] };
        self.trash_due()
            .into_iter()
            .filter(|p| self.purge_locked(&p.item.entry.id).is_ok())
            .collect()
    }

    /// Finishes or undoes trash moves and restores a killed process left.
    /// Called under the repo lock; with `apply` false, only says what it would do.
    pub(crate) fn recover_trash(&self, apply: bool) -> Vec<String> {
        let mut actions = vec![];
        let Ok(rd) = std::fs::read_dir(self.layout().trash_dir()) else {
            return actions;
        };
        for d in rd.flatten() {
            let dir = d.path();
            let id = d.file_name().to_string_lossy().to_string();
            let has_clone = dir.join(CLONE).is_dir();
            let Some(e) = read_json::<TrashEntry>(&dir.join(ENTRY)).ok().flatten() else {
                if !has_clone && valid_id(&id) && dir.is_dir() {
                    actions.push(format!("remove half-made trash entry {id}"));
                    if apply {
                        let _ = std::fs::remove_dir_all(&dir);
                    }
                }
                continue;
            };
            if e.id != id || !valid_id(&id) {
                continue;
            }
            match (&e.restoring, has_clone) {
                (None, true) => {}
                (Some(target), true) => {
                    actions.push(format!(
                        "put {} back in the trash: its restore was interrupted",
                        e.name
                    ));
                    if apply && self.pieces_to_trash(&e, target).is_ok() {
                        let mut e = e.clone();
                        e.restoring = None;
                        let _ = write_json(&dir.join(ENTRY), &e);
                    }
                }
                (restoring, false) => {
                    let live = restoring.clone().unwrap_or_else(|| e.name.clone());
                    if self.clone_meta(&live).ok().flatten().is_none() {
                        if self.trash_admin(&id).exists()
                            || self.store().is_ok_and(|s| s.trash_holds(&self.layout(), &id))
                        {
                            actions.push(format!("trash entry {id} lost its clone folder; left alone"));
                        } else {
                            actions.push(format!("remove empty trash entry {id}"));
                            if apply {
                                let _ = self.drop_entry(&e);
                            }
                        }
                        continue;
                    }
                    actions.push(match restoring {
                        Some(_) => format!("finish restoring {live}"),
                        None => format!("put back clone {live}: its move to the trash was interrupted"),
                    });
                    if apply {
                        let _ = self.pieces_to_live(&e, &live).and_then(|()| match restoring {
                            Some(_) => self.finish_restore(&e, &live),
                            None => self.drop_entry(&e),
                        });
                    }
                }
            }
        }
        actions
    }

    /// Takes the trash's git leftovers along when `deinit` deletes the state.
    pub(crate) fn drop_trash_git(&self) {
        for e in self.entries() {
            let _ = git::run_ok(&self.root, &["update-ref", "-d", &trash_ref(&e.id)]);
        }
        self.drop_refs("refs/clove/trash-checkpoints/");
        let _ = std::fs::remove_dir_all(self.common_dir.join("clove-trash"));
    }
}

/// What the removal knows that the clone's record doesn't.
pub(crate) struct TrashEntryInput {
    pub branch: Option<String>,
    pub head: Option<String>,
    pub by: By,
    pub reason: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: &str, bytes: u64) -> TrashItem {
        TrashItem {
            entry: TrashEntry {
                id: id.into(),
                name: id.into(),
                path: "/x".into(),
                branch: None,
                head: None,
                branch_deleted: false,
                slot: None,
                at: 0,
                by: By::Hand,
                reason: None,
                restoring: None,
                placed: None,
            },
            bytes: Some(bytes),
            checkpoints: 0,
            expires_at: 0,
        }
    }

    #[test]
    fn forced_changes_survive_only_in_the_trash() {
        assert_eq!(
            forced_changes_fate(7 * 86_400, false),
            "go to the trash with the clone (restorable for 7d)"
        );
        assert_eq!(
            forced_changes_fate(2 * 86_400, false),
            "go to the trash with the clone (restorable for 2d)"
        );
        assert_eq!(
            forced_changes_fate(7 * 86_400, true),
            "are deleted with the clone, for good"
        );
        assert_eq!(
            forced_changes_fate(0, false),
            "are deleted with the clone, for good"
        );
    }

    #[test]
    fn low_disk_takes_the_oldest_until_enough_comes_back() {
        let v = [item("a", 5), item("b", 5), item("c", 5)];
        assert_eq!(pressure_victims(&v, 0), Vec::<String>::new());
        assert_eq!(pressure_victims(&v, 6), ["a", "b"]);
        assert_eq!(pressure_victims(&v, 100), ["a", "b", "c"]);
        let unknown = [
            TrashItem {
                bytes: None,
                ..item("a", 0)
            },
            item("b", 5),
        ];
        assert_eq!(pressure_victims(&unknown, 5), ["a", "b"]);
    }

    #[test]
    fn space_wanted_is_ten_percent_capped() {
        assert_eq!(space_wanted(100 << 30, None), 10 << 30);
        assert_eq!(space_wanted(2 << 40, None), 50 << 30);
    }

    #[test]
    fn space_wanted_follows_min_free_uncapped() {
        assert_eq!(space_wanted(2 << 40, Some(MinFree::Percent(10))), (2 << 40) / 10);
        assert_eq!(space_wanted(2 << 40, Some(MinFree::Bytes(80 << 30))), 80 << 30);
        assert_eq!(space_wanted(2 << 40, Some(MinFree::Bytes(0))), 0);
        assert_eq!(space_wanted(2 << 40, Some(MinFree::Percent(0))), 0);
    }

    #[test]
    fn ids_never_name_paths() {
        for bad in ["", ".", "..", "../x", "a/b", ".hidden"] {
            assert!(!valid_id(bad), "{bad:?}");
        }
        assert!(valid_id("feat-x-1795955309"));
    }
}
