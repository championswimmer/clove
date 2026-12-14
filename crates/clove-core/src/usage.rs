//! Disk usage of a repo's clove state, with copy-on-write sharing counted
//! once (`clove du`).
//!
//! Every byte on disk is put in exactly one item, so the items add up to the
//! total: the golden image gets all its blocks, every other item the blocks
//! no other item holds, and blocks two or more clones share outside the
//! golden image (mostly an older golden image they were made from) go in one
//! "shared" item.
//!
//! - macOS: each image file's physical extents (`F_LOG2PHYS_EXT`) are merged
//!   in one sweep, so the split is exact. Mapping a 16 GB image takes ~0.1 s.
//! - Linux: the pool image's allocated size is the exact total; the split
//!   comes from btrfs qgroups, and is unknown when quotas are off.

use crate::backend::Backend;
use crate::repo::{Clove, read_json};
use crate::util::now_unix;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum UsageKind {
    /// The current golden image.
    Golden,
    Clone,
    /// The clone made ahead of time (macOS).
    Spare,
    /// A removed clone kept for `clove restore`, its checkpoints included.
    Trash,
    /// Blocks two or more clones (or trash entries) share outside the golden
    /// image: mostly an older golden image they were all made from.
    Shared,
    /// A golden generation other than the current one (a refresh under way).
    OldGolden,
    /// An image file clove keeps no record of (an interrupted operation).
    Leftover,
    /// Linux: free space inside the pool image that the host still holds.
    Slack,
    /// Records, git index snapshots and locks under the state folder.
    State,
    Logs,
}

/// How far the split between items can be trusted. The total is exact either way.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Split {
    Exact,
    /// From btrfs quotas: right for clones that share nothing but the golden image.
    Approximate,
    /// Only the total is known.
    Unknown,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CheckpointUsage {
    pub id: String,
    /// Blocks only this checkpoint holds: what dropping it frees.
    pub own_bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct UsageItem {
    pub kind: UsageKind,
    pub name: String,
    /// Its share of the total: blocks no other item holds (the golden image:
    /// all its blocks). The items' `bytes` add up to the total.
    pub bytes: u64,
    /// Allocated size of its files, shared blocks included: what `du` says.
    pub referenced_bytes: u64,
    /// Of `referenced_bytes`, the blocks it shares with the current golden image.
    pub shared_with_golden: u64,
    /// What deleting it would free now. None when it can't go on its own.
    pub freed_bytes: Option<u64>,
    /// Its worktree, where `clove du --inside` can look.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<PathBuf>,
    /// Trash entry id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub checkpoints: Vec<CheckpointUsage>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RepoUsage {
    pub repo: String,
    pub root: PathBuf,
    pub backend: Option<Backend>,
    /// What this repo's clove state takes on disk, shared blocks once.
    pub total_bytes: u64,
    /// The image files' allocated sizes added up, as `du` or Finder would:
    /// shared blocks counted once per file.
    pub naive_bytes: u64,
    pub split: Split,
    /// How the numbers were measured, and what they can't say.
    pub method: String,
    pub items: Vec<UsageItem>,
    /// Folder holding the state (`~/.clove/repos/<id>`).
    pub state: PathBuf,
    pub measured_at: u64,
    pub took_ms: f64,
    /// The clones, trash entries and golden generation it was measured with.
    #[serde(default)]
    pub key: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct AllUsage {
    pub repos: Vec<RepoUsage>,
    /// Every repo's total, plus `home_bytes`.
    pub total_bytes: u64,
    pub naive_bytes: u64,
    /// clove's own files outside any repo's folder (caches, sessions, logs).
    pub home_bytes: u64,
    /// The disk holding `~/.clove`: (free, size).
    pub disk_free: Option<u64>,
    pub disk_total: Option<u64>,
}

/// What a worktree holds, by folder: `clove du --inside`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Inside {
    pub what: String,
    pub path: PathBuf,
    /// Allocated size of its files, each hard link once.
    pub bytes: u64,
    pub files: u64,
    /// What the volume it is on says is used, when it is a volume of its own
    /// (a clone on macOS). It can be less than `bytes`: files APFS cloned
    /// inside the volume count once per file in the walk.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub volume_used: Option<u64>,
    /// Its top-level entries, biggest first.
    pub entries: Vec<InsideEntry>,
    /// The same bytes by kind of folder, wherever it is nested.
    pub kinds: Vec<InsideEntry>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    pub took_ms: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct InsideEntry {
    pub name: String,
    pub bytes: u64,
    pub files: u64,
}

impl RepoUsage {
    pub fn item(&self, kind: UsageKind) -> Option<&UsageItem> {
        self.items.iter().find(|i| i.kind == kind)
    }
}

impl Clove {
    /// Where this repo's disk goes. Reused for a minute; the app shows the
    /// last saved answer while it measures again.
    pub fn disk_usage(&self) -> RepoUsage {
        let key = format!("disk-usage:{}", self.root.display());
        let (state, me) = (self.state.clone(), self.root.clone());
        let v = crate::memo::get_aged_saved(&key, &state, crate::memo::SIZE_TTL, move || {
            match Clove::open(&me) {
                Ok(c) => c.measure_usage(),
                Err(_) => empty_usage(&me),
            }
        });
        // A clone made, removed or purged, or a refresh, makes the saved
        // answer wrong at once; only growth inside clones waits a minute.
        let now = self.usage_key();
        if v.key == now {
            return v;
        }
        crate::memo::get_aged(&format!("{key}:{now}"), crate::memo::SIZE_TTL, || {
            self.measure_usage()
        })
    }

    /// What the set of images looks like, without measuring any.
    fn usage_key(&self) -> String {
        let names = |d: PathBuf| -> String {
            let mut v: Vec<String> = std::fs::read_dir(d)
                .map(|rd| {
                    rd.flatten()
                        .map(|e| e.file_name().to_string_lossy().to_string())
                        .collect()
                })
                .unwrap_or_default();
            v.sort();
            v.join(",")
        };
        let l = self.layout();
        format!(
            "{}|{}|{}|{:?}",
            names(l.clones_dir()),
            names(l.trash_dir()),
            names(l.spare_dir()),
            self.current_generation().ok().flatten()
        )
    }

    /// Measures now, without the memo.
    pub fn measure_usage(&self) -> RepoUsage {
        let started = Instant::now();
        let record = self.record().ok().flatten();
        let backend = record.as_ref().map(|r| r.backend);
        let scan = scan_state(&self.state, backend.map_or("", |b| b.file_name()));
        let current = self.current_generation().ok().flatten();
        let groups = self.groups(&scan, current);
        let mut u = match backend {
            #[cfg(target_os = "linux")]
            Some(Backend::Btrfs) => self.split_btrfs(&scan),
            _ => split_extents(&groups),
        };
        u.state_items(&scan);
        u.items
            .sort_by(|a, b| a.kind.cmp(&b.kind).then(b.bytes.cmp(&a.bytes)));
        u.repo = self.name.clone();
        u.root = self.root.clone();
        u.backend = backend;
        u.state = self.state.clone();
        u.measured_at = now_unix();
        u.took_ms = started.elapsed().as_secs_f64() * 1000.0;
        u.key = self.usage_key();
        u
    }

    /// Image files grouped into what can be removed together, by where they sit.
    fn groups(&self, scan: &Scan, current: Option<u32>) -> Vec<Group> {
        let mut by: BTreeMap<(UsageKind, String), Group> = BTreeMap::new();
        for f in &scan.images {
            let rel = f.path.strip_prefix(&self.state).unwrap_or(&f.path);
            let parts: Vec<String> = rel.iter().map(|p| p.to_string_lossy().to_string()).collect();
            let p: Vec<&str> = parts.iter().map(String::as_str).collect();
            let (kind, name, checkpoint) = match p.as_slice() {
                ["golden", g, _] if current.is_some_and(|c| *g == format!("gen-{c}")) => {
                    (UsageKind::Golden, format!("golden image ({g})"), None)
                }
                ["golden", g, _] => (UsageKind::OldGolden, format!("golden image ({g})"), None),
                ["clones", n, _] => (UsageKind::Clone, n.to_string(), None),
                ["clones", n, "checkpoints", id, _] => {
                    (UsageKind::Clone, n.to_string(), Some(id.to_string()))
                }
                ["spare", _] => (UsageKind::Spare, "spare".into(), None),
                ["trash", id, "clone", _] => (UsageKind::Trash, id.to_string(), None),
                ["trash", id, "clone", "checkpoints", cp, _] => {
                    (UsageKind::Trash, id.to_string(), Some(cp.to_string()))
                }
                _ => (UsageKind::Leftover, rel.display().to_string(), None),
            };
            let g = by.entry((kind, name.clone())).or_insert_with(|| Group {
                kind,
                name: name.clone(),
                path: None,
                id: None,
                files: vec![],
            });
            g.files.push(Member {
                path: f.path.clone(),
                allocated: f.allocated,
                checkpoint,
            });
        }
        let mut out: Vec<Group> = by.into_values().collect();
        for g in &mut out {
            match g.kind {
                UsageKind::Clone => g.path = Some(self.clone_worktree(&g.name)),
                UsageKind::Trash => {
                    let entry: Option<crate::trash::TrashEntry> =
                        read_json(&self.layout().trash_entry(&g.name).join("entry.json"))
                            .ok()
                            .flatten();
                    g.id = Some(g.name.clone());
                    if let Some(e) = entry {
                        g.name = e.name;
                    }
                }
                _ => {}
            }
        }
        out
    }

    #[cfg(target_os = "linux")]
    fn split_btrfs(&self, scan: &Scan) -> RepoUsage {
        let l = self.layout();
        let image = crate::backend::btrfs::image_path(&l);
        let allocated = scan
            .images
            .iter()
            .find(|f| f.path == image)
            .map_or(0, |f| f.allocated);
        let root = l.clone_root();
        let mut u = RepoUsage {
            total_bytes: allocated,
            naive_bytes: allocated,
            ..empty_usage(&self.root)
        };
        let used = crate::backend::is_mounted(&root)
            .then(|| crate::backend::fs_used_bytes(&root))
            .flatten();
        let Some(used) = used else {
            u.split = Split::Unknown;
            u.method =
                "the pool image's allocated size; it isn't mounted, so nothing inside it can be measured"
                    .into();
            u.items.push(item(
                UsageKind::Leftover,
                "pool image (not mounted)",
                allocated,
                None,
            ));
            return u;
        };
        let quotas = crate::backend::btrfs::quota_enabled(&root) == Some(true);
        let slack = allocated.saturating_sub(used);
        if !quotas {
            u.split = Split::Unknown;
            u.method = "btrfs quotas are off on this volume (kernel older than 6.7, or made before quotas): \
                        the total is the pool image's allocated size, exact; the split between golden image \
                        and clones can't be known"
                .into();
            u.items
                .push(item(UsageKind::Golden, "golden image and clones", used, None));
            if slack > 0 {
                u.items.push(item(
                    UsageKind::Slack,
                    "free space inside the pool image",
                    slack,
                    None,
                ));
            }
            return u;
        }
        u.split = Split::Approximate;
        u.method = "the pool image's allocated size (exact), split by btrfs quota groups: a clone's own \
                    bytes are what its quota group holds alone"
            .into();
        let q = |p: &Path| crate::backend::btrfs::qgroup_bytes(p).unwrap_or((0, 0));
        let mut others = 0;
        for name in self.clone_names().unwrap_or_default() {
            let (refd, excl) = q(&l.clone_mount(&name));
            let checkpoints: Vec<CheckpointUsage> = crate::backend::btrfs::checkpoint_subvolumes(&l, &name)
                .into_iter()
                .map(|(id, p)| CheckpointUsage {
                    id,
                    own_bytes: q(&p).1,
                })
                .collect();
            let bytes = excl + checkpoints.iter().map(|c| c.own_bytes).sum::<u64>();
            others += bytes;
            u.items.push(UsageItem {
                path: Some(self.clone_worktree(&name)),
                referenced_bytes: refd,
                shared_with_golden: refd.saturating_sub(excl),
                checkpoints,
                ..item(UsageKind::Clone, &name, bytes, Some(bytes))
            });
        }
        for e in self.trash_entries() {
            let bytes = self.store().map_or(0, |s| s.trash_bytes(&l, &e.id));
            others += bytes;
            u.items.push(UsageItem {
                id: Some(e.id.clone()),
                referenced_bytes: bytes,
                ..item(UsageKind::Trash, &e.name, bytes, Some(bytes))
            });
        }
        let golden = used.saturating_sub(others);
        u.items.push(UsageItem {
            path: Some(self.root.clone()),
            referenced_bytes: golden,
            ..item(UsageKind::Golden, "golden image", golden, None)
        });
        if slack > 0 {
            u.items.push(item(
                UsageKind::Slack,
                "free space inside the pool image",
                slack,
                None,
            ));
        }
        u
    }

    /// What a clone, the golden image (`golden`) or the main checkout (`main`)
    /// holds, by folder. Reused for ten minutes.
    pub fn disk_usage_inside(&self, what: &str) -> anyhow::Result<Inside> {
        let (path, volume, note) = self.inside_target(what)?;
        let key = format!("inside:{}", path.display());
        let (what, p) = (what.to_string(), path.clone());
        let mut v = crate::memo::get_aged_saved(&key, &self.state, INSIDE_TTL, move || {
            walk_inside(&what, &p, volume)
        });
        if v.note.is_none() {
            v.note = note;
        }
        Ok(v)
    }

    fn inside_target(&self, what: &str) -> anyhow::Result<(PathBuf, bool, Option<String>)> {
        if what == "main" {
            return Ok((
                self.root.clone(),
                false,
                Some("the main checkout: yours, not clove's".into()),
            ));
        }
        if what == "golden" {
            let Some(g) = self.golden_meta()? else {
                anyhow::bail!("{} has no golden image yet", self.name);
            };
            #[cfg(target_os = "linux")]
            {
                let p = self
                    .clone_root()
                    .join(".clove-gens")
                    .join(format!("gen-{}", g.generation))
                    .join(&self.name);
                if p.is_dir() {
                    return Ok((p, false, None));
                }
            }
            // The golden image stays unmounted; a ready spare is a copy of it.
            if matches!(self.spare_state(), crate::spare::SpareState::Ready(n) if n == g.generation) {
                return Ok((
                    self.spare_mount().join(&self.name),
                    true,
                    Some("read through the spare, a mounted copy of the golden image".into()),
                ));
            }
            anyhow::bail!(
                "the golden image isn't mounted and there is no ready spare to read it through; \
                 `clove du --inside <clone>` reads a clone instead"
            );
        }
        let name = self.resolve(what)?;
        let path = self.clone_worktree(&name);
        if !path.is_dir() {
            anyhow::bail!("{name} isn't mounted (`clove mount {name}`)");
        }
        Ok((path, !self.shared_volume(), None))
    }
}

impl AllUsage {
    pub fn of(repos: Vec<RepoUsage>) -> Self {
        let home = crate::repo::state_home();
        let home_bytes = scan_home(&home);
        let space = crate::util::disk_space(&home);
        AllUsage {
            total_bytes: repos.iter().map(|r| r.total_bytes).sum::<u64>() + home_bytes,
            naive_bytes: repos.iter().map(|r| r.naive_bytes).sum::<u64>() + home_bytes,
            home_bytes,
            disk_free: space.map(|s| s.0),
            disk_total: space.map(|s| s.1),
            repos,
        }
    }
}

/// Every repo clove manages, measured in parallel.
pub fn disk_usage_all() -> AllUsage {
    let roots: Vec<PathBuf> = crate::repo::known_repos().into_iter().map(|r| r.root).collect();
    let repos: Vec<RepoUsage> = std::thread::scope(|s| {
        let handles: Vec<_> = roots
            .iter()
            .map(|r| s.spawn(move || Clove::open(r).ok().map(|c| c.disk_usage())))
            .collect();
        handles
            .into_iter()
            .filter_map(|h| h.join().ok().flatten())
            .collect()
    });
    AllUsage::of(repos)
}

const INSIDE_TTL: Duration = Duration::from_secs(600);

fn empty_usage(root: &Path) -> RepoUsage {
    RepoUsage {
        repo: String::new(),
        root: root.to_path_buf(),
        backend: None,
        total_bytes: 0,
        naive_bytes: 0,
        split: Split::Exact,
        method: String::new(),
        items: vec![],
        state: PathBuf::new(),
        measured_at: 0,
        took_ms: 0.0,
        key: String::new(),
    }
}

fn item(kind: UsageKind, name: &str, bytes: u64, freed: Option<u64>) -> UsageItem {
    UsageItem {
        kind,
        name: name.to_string(),
        bytes,
        referenced_bytes: bytes,
        shared_with_golden: 0,
        freed_bytes: freed,
        path: None,
        id: None,
        checkpoints: vec![],
    }
}

impl RepoUsage {
    /// Adds the state and log files, which nothing else shares.
    fn state_items(&mut self, scan: &Scan) {
        for (kind, name, bytes) in [
            (UsageKind::State, "records and git state", scan.state),
            (UsageKind::Logs, "logs", scan.logs),
        ] {
            if bytes > 0 {
                self.total_bytes += bytes;
                self.naive_bytes += bytes;
                self.items.push(item(kind, name, bytes, None));
            }
        }
    }
}

// ---- the state folder ------------------------------------------------------

struct ImageFile {
    path: PathBuf,
    allocated: u64,
}

#[derive(Default)]
struct Scan {
    images: Vec<ImageFile>,
    state: u64,
    logs: u64,
}

/// Walks the state folder without leaving its filesystem (a mounted golden
/// image sits under `mnt/`). Image files are listed; the rest is summed.
fn scan_state(state: &Path, image_name: &str) -> Scan {
    let mut scan = Scan::default();
    let Ok(top) = std::fs::symlink_metadata(state) else {
        return scan;
    };
    let mut stack = vec![state.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        for e in rd.flatten() {
            let Ok(m) = e.metadata() else { continue };
            let path = e.path();
            if m.dev() != top.dev() {
                continue;
            }
            if m.is_dir() {
                stack.push(path);
                continue;
            }
            if !m.is_file() {
                continue;
            }
            let allocated = m.blocks() * 512;
            let name = e.file_name().to_string_lossy().to_string();
            if is_image(&name, image_name) {
                scan.images.push(ImageFile { path, allocated });
            } else if path.strip_prefix(state).is_ok_and(|r| r.starts_with("logs")) {
                scan.logs += allocated;
            } else {
                scan.state += allocated;
            }
        }
    }
    scan.images.sort_by(|a, b| a.path.cmp(&b.path));
    scan
}

fn is_image(name: &str, image_name: &str) -> bool {
    let images = [
        Backend::Asif.file_name(),
        Backend::Sparse.file_name(),
        Backend::Btrfs.file_name(),
    ];
    images.contains(&name)
        || (!image_name.is_empty() && name == image_name)
        || images
            .iter()
            .any(|i| name.strip_prefix(i).is_some_and(|r| r.starts_with('.')))
}

/// `~/.clove` outside `repos/`: caches, sessions, logs, the service's binary.
fn scan_home(home: &Path) -> u64 {
    let Ok(top) = std::fs::symlink_metadata(home) else {
        return 0;
    };
    let mut total = 0;
    let mut stack = vec![home.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        for e in rd.flatten() {
            let Ok(m) = e.metadata() else { continue };
            if m.dev() != top.dev() || (dir == home && e.file_name() == "repos") {
                continue;
            }
            if m.is_dir() {
                stack.push(e.path());
            } else if m.is_file() {
                total += m.blocks() * 512;
            }
        }
    }
    total
}

// ---- the split by physical extents (macOS) ----------------------------------

struct Group {
    kind: UsageKind,
    name: String,
    path: Option<PathBuf>,
    id: Option<String>,
    files: Vec<Member>,
}

struct Member {
    path: PathBuf,
    allocated: u64,
    /// The checkpoint it is the image of, or None for the live image.
    checkpoint: Option<String>,
}

/// Per group and per file: how the blocks fall. Indexes match the input.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Sweep {
    pub total: u64,
    /// Blocks only this group holds.
    pub group_own: Vec<u64>,
    /// Blocks this group shares with the golden group.
    pub group_golden: Vec<u64>,
    /// Blocks only this file holds.
    pub file_own: Vec<u64>,
    /// Blocks held by 2+ groups, none of them the golden one.
    pub shared: u64,
}

/// Merges extents `(start, end, file)` where `group_of[file]` names each
/// file's group, `golden` the group that owns every block it holds.
pub(crate) fn sweep(
    extents: &[(u64, u64, usize)],
    group_of: &[usize],
    groups: usize,
    golden: Option<usize>,
) -> Sweep {
    let mut events: Vec<(u64, bool, usize)> = Vec::with_capacity(extents.len() * 2);
    for &(a, b, f) in extents {
        if b > a {
            events.push((a, true, f));
            events.push((b, false, f));
        }
    }
    events.sort_unstable_by_key(|e| (e.0, e.1));
    let mut s = Sweep {
        group_own: vec![0; groups],
        group_golden: vec![0; groups],
        file_own: vec![0; group_of.len()],
        ..Default::default()
    };
    let mut file_n = vec![0u32; group_of.len()];
    let mut group_n = vec![0u32; groups];
    let (mut files, mut active): (Vec<usize>, Vec<usize>) = (vec![], vec![]);
    let mut at = 0;
    for (pos, start, f) in events {
        let len = pos - at;
        if len > 0 && !active.is_empty() {
            s.total += len;
            if let Some(g) = golden.filter(|&g| group_n[g] > 0) {
                for &o in active.iter().filter(|&&o| o != g) {
                    s.group_golden[o] += len;
                }
                if active.len() == 1 {
                    s.group_own[g] += len;
                }
            } else if active.len() == 1 {
                s.group_own[active[0]] += len;
            } else {
                s.shared += len;
            }
            if files.len() == 1 {
                s.file_own[files[0]] += len;
            }
        }
        at = pos;
        let g = group_of[f];
        if start {
            file_n[f] += 1;
            if file_n[f] == 1 {
                files.push(f);
            }
            group_n[g] += 1;
            if group_n[g] == 1 {
                active.push(g);
            }
        } else {
            file_n[f] -= 1;
            if file_n[f] == 0 {
                files.retain(|&x| x != f);
            }
            group_n[g] -= 1;
            if group_n[g] == 0 {
                active.retain(|&x| x != g);
            }
        }
    }
    s
}

fn split_extents(groups: &[Group]) -> RepoUsage {
    let mut u = empty_usage(Path::new(""));
    let files: Vec<(usize, &Member)> = groups
        .iter()
        .enumerate()
        .flat_map(|(gi, g)| g.files.iter().map(move |m| (gi, m)))
        .collect();
    u.naive_bytes = files.iter().map(|(_, m)| m.allocated).sum();
    let mut extents = vec![];
    let mut mapped = true;
    for (fi, (_, m)) in files.iter().enumerate() {
        match physical_extents(&m.path) {
            Some(v) => extents.extend(v.into_iter().map(|(a, b)| (a, b, fi))),
            None => mapped = false,
        }
    }
    let golden = groups.iter().position(|g| g.kind == UsageKind::Golden);
    if !mapped {
        u.split = Split::Unknown;
        u.method = "the image files' allocated sizes added up: this filesystem can't say which blocks \
                    they share"
            .into();
        u.total_bytes = u.naive_bytes;
        for g in groups {
            let bytes = g.files.iter().map(|m| m.allocated).sum();
            u.items.push(UsageItem {
                path: g.path.clone(),
                id: g.id.clone(),
                ..item(g.kind, &g.name, bytes, None)
            });
        }
        return u;
    }
    let group_of: Vec<usize> = files.iter().map(|(g, _)| *g).collect();
    let s = sweep(&extents, &group_of, groups.len(), golden);
    u.split = Split::Exact;
    u.method = "each image file's physical blocks on the APFS volume (F_LOG2PHYS_EXT), merged so a \
                block shared by clones counts once"
        .into();
    u.total_bytes = s.total;
    for (gi, g) in groups.iter().enumerate() {
        let referenced = g.files.iter().map(|m| m.allocated).sum();
        let is_golden = Some(gi) == golden;
        let checkpoints = files
            .iter()
            .enumerate()
            .filter(|(_, (fg, _))| *fg == gi)
            .filter_map(|(fi, (_, m))| {
                Some(CheckpointUsage {
                    id: m.checkpoint.clone()?,
                    own_bytes: s.file_own[fi],
                })
            })
            .collect();
        u.items.push(UsageItem {
            kind: g.kind,
            name: g.name.clone(),
            bytes: if is_golden { referenced } else { s.group_own[gi] },
            referenced_bytes: referenced,
            shared_with_golden: if is_golden { 0 } else { s.group_golden[gi] },
            freed_bytes: Some(s.group_own[gi]),
            path: g.path.clone(),
            id: g.id.clone(),
            checkpoints,
        });
    }
    if s.shared > 0 {
        u.items.push(item(
            UsageKind::Shared,
            "shared by clones, not in the golden image",
            s.shared,
            None,
        ));
    }
    u
}

/// (start, end) of the physical extents holding `path`'s data, device offsets.
#[cfg(target_os = "macos")]
fn physical_extents(path: &Path) -> Option<Vec<(u64, u64)>> {
    use std::os::fd::AsRawFd;
    let f = std::fs::File::open(path).ok()?;
    let fd = f.as_raw_fd();
    let size = f.metadata().ok()?.len() as i64;
    let mut out = vec![];
    let mut off = 0i64;
    while off < size {
        // SAFETY: lseek on an open fd; no memory involved.
        let data = unsafe { libc::lseek(fd, off, libc::SEEK_DATA) };
        if data < 0 {
            break;
        }
        // SAFETY: as above.
        let hole = unsafe { libc::lseek(fd, data, libc::SEEK_HOLE) };
        let hole = if hole < 0 { size } else { hole };
        let mut o = data;
        while o < hole {
            let mut l2p = libc::log2phys {
                l2p_flags: 0,
                l2p_contigbytes: hole - o,
                l2p_devoffset: o,
            };
            // SAFETY: F_LOG2PHYS_EXT reads and fills the log2phys we pass.
            if unsafe { libc::fcntl(fd, libc::F_LOG2PHYS_EXT, &mut l2p) } != 0 {
                return None;
            }
            let (len, dev) = (l2p.l2p_contigbytes, l2p.l2p_devoffset);
            if len <= 0 {
                break;
            }
            out.push((dev as u64, (dev + len) as u64));
            o += len;
        }
        off = hole;
    }
    Some(out)
}

#[cfg(not(target_os = "macos"))]
fn physical_extents(_path: &Path) -> Option<Vec<(u64, u64)>> {
    None
}

// ---- inside a worktree --------------------------------------------------------

/// Folders that are worth naming wherever they are nested, first match wins.
const KINDS: &[(&str, &[&str])] = &[
    ("node_modules", &["node_modules"]),
    ("target", &["target"]),
    (".git", &[".git"]),
    ("python envs", &[".venv", "venv", "__pycache__"]),
    (
        "build output",
        &["dist", "build", ".next", ".turbo", ".nuxt", "out", ".svelte-kit"],
    ),
    ("caches", &[".cache", ".gradle", ".parcel-cache"]),
];

fn kind_of(name: &str) -> Option<usize> {
    KINDS.iter().position(|(_, names)| names.contains(&name))
}

#[derive(Default)]
struct Tally {
    bytes: u64,
    files: u64,
    kinds: Vec<u64>,
}

fn walk_inside(what: &str, path: &Path, volume: bool) -> Inside {
    let started = Instant::now();
    let seen = std::sync::Mutex::new(HashSet::<(u64, u64)>::new());
    let top: Vec<(String, PathBuf, bool)> = std::fs::read_dir(path)
        .map(|rd| {
            rd.flatten()
                .map(|e| {
                    let dir = e.file_type().is_ok_and(|t| t.is_dir());
                    (e.file_name().to_string_lossy().to_string(), e.path(), dir)
                })
                .collect()
        })
        .unwrap_or_default();
    let dev = std::fs::symlink_metadata(path).map(|m| m.dev()).unwrap_or(0);
    let next = std::sync::atomic::AtomicUsize::new(0);
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get()).min(8);
    let results: Vec<(usize, Tally)> = std::thread::scope(|s| {
        let handles: Vec<_> = (0..threads)
            .map(|_| {
                s.spawn(|| {
                    let mut out = vec![];
                    loop {
                        let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        let Some((name, p, _)) = top.get(i) else { break };
                        let mut t = Tally {
                            kinds: vec![0; KINDS.len() + 1],
                            ..Default::default()
                        };
                        tally(p, kind_of(name), dev, &seen, &mut t);
                        out.push((i, t));
                    }
                    out
                })
            })
            .collect();
        handles
            .into_iter()
            .flat_map(|h| h.join().unwrap_or_default())
            .collect()
    });
    let mut entries = vec![];
    let mut kinds = vec![0u64; KINDS.len() + 1];
    let mut kind_files = vec![0u64; KINDS.len() + 1];
    let (mut bytes, mut files) = (0, 0);
    for (i, t) in results {
        let (name, _, dir) = &top[i];
        bytes += t.bytes;
        files += t.files;
        for (k, b) in t.kinds.iter().enumerate() {
            kinds[k] += b;
        }
        if let Some(k) = kind_of(name) {
            kind_files[k] += t.files;
        }
        entries.push(InsideEntry {
            name: if *dir { format!("{name}/") } else { name.clone() },
            bytes: t.bytes,
            files: t.files,
        });
    }
    entries.sort_by(|a, b| b.bytes.cmp(&a.bytes).then(a.name.cmp(&b.name)));
    let mut kinds: Vec<InsideEntry> = kinds
        .into_iter()
        .enumerate()
        .filter(|(_, b)| *b > 0)
        .map(|(k, b)| InsideEntry {
            name: KINDS.get(k).map_or("everything else", |(n, _)| n).to_string(),
            bytes: b,
            files: 0,
        })
        .collect();
    kinds.sort_by_key(|k| std::cmp::Reverse(k.bytes));
    let volume_used = volume.then(|| volume_used(path)).flatten();
    Inside {
        what: what.to_string(),
        path: path.to_path_buf(),
        bytes,
        files,
        volume_used,
        entries,
        kinds,
        note: None,
        took_ms: started.elapsed().as_secs_f64() * 1000.0,
    }
}

fn tally(
    path: &Path,
    kind: Option<usize>,
    dev: u64,
    seen: &std::sync::Mutex<HashSet<(u64, u64)>>,
    t: &mut Tally,
) {
    let Ok(m) = std::fs::symlink_metadata(path) else {
        return;
    };
    if m.dev() != dev {
        return;
    }
    if m.is_dir() {
        let Ok(rd) = std::fs::read_dir(path) else { return };
        for e in rd.flatten() {
            let name = e.file_name();
            let k = kind.or_else(|| kind_of(&name.to_string_lossy()));
            tally(&e.path(), k, dev, seen, t);
        }
        return;
    }
    if m.nlink() > 1
        && !seen
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert((m.dev(), m.ino()))
    {
        return;
    }
    let b = m.blocks() * 512;
    t.bytes += b;
    t.files += 1;
    t.kinds[kind.unwrap_or(KINDS.len())] += b;
}

/// What the APFS volume holding `path` says it uses. statfs can't say: an
/// image's volumes report free space bounded by the host disk's.
#[cfg(target_os = "macos")]
fn volume_used(path: &Path) -> Option<u64> {
    use std::os::unix::ffi::OsStrExt;
    let c = std::ffi::CString::new(path.as_os_str().as_bytes()).ok()?;
    // SAFETY: zeroed attrlist is valid; we set the fields getattrlist reads.
    let mut al: libc::attrlist = unsafe { std::mem::zeroed() };
    al.bitmapcount = libc::ATTR_BIT_MAP_COUNT;
    al.volattr = libc::ATTR_VOL_INFO | libc::ATTR_VOL_SPACEUSED;
    #[repr(C, packed(4))]
    struct Buf {
        len: u32,
        used: libc::off_t,
    }
    let mut buf = Buf { len: 0, used: 0 };
    // SAFETY: buf is large enough for the one attribute requested.
    let rc = unsafe {
        libc::getattrlist(
            c.as_ptr(),
            (&mut al as *mut libc::attrlist).cast(),
            (&mut buf as *mut Buf).cast(),
            std::mem::size_of::<Buf>(),
            0,
        )
    };
    let used = buf.used;
    (rc == 0 && used > 0).then_some(used as u64)
}

#[cfg(not(target_os = "macos"))]
fn volume_used(_path: &Path) -> Option<u64> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_block_shared_with_the_golden_image_counts_once_and_for_the_golden_image() {
        // golden (group 0, file 0): 0..100; clone (group 1, file 1): 0..60 shared, 200..230 its own.
        let ext = [(0, 100, 0), (0, 60, 1), (200, 230, 1)];
        let s = sweep(&ext, &[0, 1], 2, Some(0));
        assert_eq!(s.total, 130);
        assert_eq!(s.group_own, vec![40, 30]);
        assert_eq!(s.group_golden, vec![0, 60]);
        assert_eq!(s.file_own, vec![40, 30]);
        assert_eq!(s.shared, 0);
    }

    #[test]
    fn blocks_two_clones_share_outside_the_golden_image_go_to_shared() {
        // Two clones of an older golden image (no current golden group).
        let ext = [(0, 50, 0), (0, 50, 1), (50, 70, 1)];
        let s = sweep(&ext, &[0, 1], 2, None);
        assert_eq!(s.total, 70);
        assert_eq!(s.shared, 50);
        assert_eq!(s.group_own, vec![0, 20]);
    }

    #[test]
    fn a_checkpoint_and_its_clone_share_within_the_group() {
        // Clone group 0: live image file 0 and checkpoint file 1.
        let ext = [(0, 40, 0), (0, 30, 1), (40, 50, 0), (100, 105, 1)];
        let s = sweep(&ext, &[0, 0], 1, None);
        assert_eq!(s.total, 55);
        assert_eq!(s.group_own, vec![55], "removing the clone frees all of it");
        assert_eq!(s.file_own, vec![20, 5], "dropping the checkpoint frees 5");
        assert_eq!(s.shared, 0);
    }

    #[test]
    fn items_add_up_to_the_total() {
        let ext = [
            (0, 100, 0),
            (0, 80, 1),
            (90, 120, 1),
            (0, 70, 2),
            (110, 115, 2),
            (300, 310, 3),
        ];
        let s = sweep(&ext, &[0, 1, 2, 3], 4, Some(0));
        let parts: u64 = 100 + s.group_own[1..].iter().sum::<u64>() + s.shared;
        assert_eq!(parts, s.total);
        assert_eq!((s.total, s.shared), (100 + 15 + 5 + 10, 5));
    }

    #[test]
    fn tells_image_files_from_state() {
        assert!(is_image("image.asif", "image.asif"));
        assert!(is_image("image.asif.rewinding", "image.asif"));
        assert!(is_image("image.sparseimage", ""));
        assert!(is_image("pool.btrfs", "pool.btrfs"));
        assert!(!is_image("meta.json", "image.asif"));
        assert!(!is_image("index", "image.asif"));
    }

    #[test]
    fn counts_hard_links_once_and_names_kinds_where_nested() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        std::fs::create_dir_all(root.join("app/node_modules/x")).unwrap();
        std::fs::write(root.join("app/node_modules/x/a.js"), vec![1u8; 64 * 1024]).unwrap();
        std::fs::hard_link(
            root.join("app/node_modules/x/a.js"),
            root.join("app/node_modules/x/b.js"),
        )
        .unwrap();
        std::fs::write(root.join("README"), vec![1u8; 8 * 1024]).unwrap();
        let v = walk_inside("x", root, false);
        assert_eq!(v.files, 2);
        assert_eq!(v.entries[0].name, "app/");
        let nm = v.kinds.iter().find(|k| k.name == "node_modules").unwrap();
        assert!(nm.bytes >= 64 * 1024 && nm.bytes < 2 * 64 * 1024, "{nm:?}");
        assert!(v.kinds.iter().any(|k| k.name == "everything else"));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn maps_a_clonefile_copy_onto_the_same_blocks() {
        let tmp = tempfile::tempdir_in(std::env::temp_dir()).unwrap();
        let a = tmp.path().join("a");
        std::fs::write(&a, vec![7u8; 1 << 20]).unwrap();
        let b = tmp.path().join("b");
        if crate::util::clonefile(&a, &b).is_err() {
            return; // not APFS
        }
        let (ea, eb) = (physical_extents(&a).unwrap(), physical_extents(&b).unwrap());
        assert_eq!(ea, eb);
        let ext: Vec<(u64, u64, usize)> = ea
            .iter()
            .map(|&(x, y)| (x, y, 0))
            .chain(eb.iter().map(|&(x, y)| (x, y, 1)))
            .collect();
        let s = sweep(&ext, &[0, 1], 2, Some(0));
        assert_eq!(s.total, 1 << 20);
        assert_eq!(s.group_golden[1], 1 << 20);
        assert_eq!(s.group_own[1], 0);
    }
}
