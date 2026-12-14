//! What `--json` prints, for the commands whose output isn't a core type
//! as is. Agents and scripts parse these: field names and order are the
//! contract (serde_json keeps declaration order).

use anstream::println;
use anyhow::Result;
use clove_core::history::Removed;
use clove_core::patch::{Change, Fold};
use clove_core::sessions::{Resume, Session};
use clove_core::stats::{Created, GoldenBuild, Stats};
use clove_core::update::Update;
use clove_core::{CloneDiff, GoldenMeta, MergeCheck, RepoSummary, Stopped, WorktreeCheck};
use serde::Serialize;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Pretty JSON on stdout: what commands print.
pub fn emit<T: Serialize + ?Sized>(v: &T) -> Result<()> {
    println!("{}", serde_json::to_string_pretty(v)?);
    Ok(())
}

/// One line of JSON on stdout: errors and hook protocol replies.
pub fn emit_line<T: Serialize + ?Sized>(v: &T) -> Result<()> {
    println!("{}", serde_json::to_string(v)?);
    Ok(())
}

#[derive(Serialize)]
pub struct Error {
    pub error: String,
}

/// `refresh --all-repos`: one per repo.
#[derive(Serialize)]
#[serde(untagged)]
pub enum RepoRefresh {
    Skipped { repo: String, skipped: String },
    Golden { repo: String, golden: GoldenMeta },
    Failed { repo: String, error: String },
}

/// `refresh --cancel`: one per repo. `cancelled` is the refresh asked to
/// stop, null when none ran; `stopped` says it let go in time.
#[derive(Serialize)]
pub struct RefreshCancel {
    pub repo: String,
    pub cancelled: Option<clove_core::RefreshProgress>,
    pub stopped: bool,
}

/// `update`: one per clone.
#[derive(Serialize)]
#[serde(untagged)]
pub enum CloneUpdate {
    Aborted { clone: String, aborted: bool },
    Updated { clone: String, update: Update },
    Failed { clone: String, error: String },
}

#[derive(Serialize)]
pub struct RemoveOut {
    pub removed: Vec<String>,
    /// Clones busy now, removed once these processes exit.
    pub when_free: BTreeMap<String, Vec<String>>,
    /// Removed clones that went to the trash (`clove restore <name>`).
    pub trashed: Vec<String>,
    pub removed_worktrees: Vec<PathBuf>,
    /// What went wrong without stopping the removal: a failed teardown, a kept branch.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
}

/// `env`: the clone's identity and every variable its commands get.
#[derive(Serialize)]
pub struct EnvOut {
    #[serde(flatten)]
    pub identity: clove_core::Identity,
    pub env: BTreeMap<String, String>,
}

#[derive(Serialize)]
pub struct PathOut<'a> {
    pub path: &'a Path,
}

#[derive(Serialize)]
pub struct Dropped<'a> {
    pub dropped: &'a str,
}

#[derive(Serialize)]
pub struct Mounted {
    pub mounted: Vec<PathBuf>,
}

/// Clone names, or the shared volume's path when there is one.
#[derive(Serialize)]
pub struct Unmounted<T> {
    pub unmounted: Vec<T>,
}

#[derive(Serialize)]
pub struct Gc<'a> {
    pub applied: bool,
    pub actions: &'a [String],
}

#[derive(Serialize)]
pub struct Spare {
    pub spare: String,
}

#[derive(Serialize)]
pub struct Deinit<'a> {
    pub deinit: &'a str,
}

#[derive(Serialize)]
pub struct HookCheck<'a> {
    pub managed: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub root: Option<&'a Path>,
}

#[derive(Serialize)]
pub struct Directory<'a> {
    pub directory: &'a Path,
}

#[derive(Serialize)]
pub struct RepoStats {
    pub repo: String,
    pub root: PathBuf,
    pub stats: Stats,
    pub created: Vec<Created>,
    pub golden_builds: Vec<GoldenBuild>,
}

#[derive(Serialize)]
pub struct LogEntry<'a> {
    #[serde(flatten)]
    pub removed: &'a Removed,
    pub repo: &'a str,
    /// The command that brings the branch back.
    pub restore: Option<String>,
    /// `clove restore <name>` while the clone is still in the trash.
    pub restore_clone: Option<String>,
}

#[derive(Serialize)]
pub struct TrashOut<'a> {
    pub entries: &'a [clove_core::TrashItem],
    pub bytes: u64,
    /// 0: the trash is off.
    pub keep_secs: u64,
    pub disk_low: bool,
    /// Free space the trash gives way to keep; 0: never.
    pub min_free_bytes: u64,
}

#[derive(Serialize)]
pub struct Prune<'a> {
    pub checks: &'a [MergeCheck],
    pub worktrees: &'a [WorktreeCheck],
    pub warning: &'a Option<String>,
    pub removed: Vec<String>,
    pub removed_worktrees: Vec<PathBuf>,
}

#[derive(Serialize)]
pub struct ConfigSet<'a> {
    pub key: &'a str,
    pub value: String,
    pub path: PathBuf,
}

#[derive(Serialize)]
pub struct ConfigUnset<'a> {
    pub key: &'a str,
    pub removed: bool,
    pub path: PathBuf,
}

#[derive(Serialize)]
pub struct Repo<'a> {
    pub name: &'a str,
    pub root: &'a Path,
    /// None when the repo no longer opens.
    pub summary: Option<&'a RepoSummary>,
}

#[derive(Serialize)]
pub struct SessionResume<'a> {
    pub session: &'a Session,
    pub resume: &'a Resume,
    pub command: String,
}

#[derive(Serialize)]
pub struct Applied<'a> {
    pub applied: &'a str,
    pub path: &'a std::path::Path,
}

#[derive(Serialize)]
pub struct PsStop {
    pub clones: BTreeMap<String, Stopped>,
    pub not_found: Vec<i32>,
}

#[derive(Serialize)]
pub struct Diff<'a> {
    #[serde(flatten)]
    pub diff: &'a CloneDiff,
    pub files: Vec<DiffFile<'a>>,
}

#[derive(Serialize)]
pub struct DiffFile<'a> {
    pub path: &'a str,
    pub old_path: &'a Option<String>,
    pub change: &'a Change,
    pub added: u32,
    pub removed: u32,
    pub binary: bool,
    /// Shown folded by default: binary, generated, a lockfile.
    pub fold: Option<Fold>,
    /// The package it belongs to; empty for the repository root.
    pub group: String,
}

/// Each output against the same value built with `json!`, on fixture data.
/// `prs`: the PR of a clone, open, merged or closed.
#[derive(Serialize)]
pub struct PrRow {
    pub repo: String,
    pub clone: String,
    pub branch: Option<String>,
    pub number: u32,
    pub state: clove_core::PrState,
    pub title: String,
    pub url: String,
    pub attention: Option<clove_core::Attention>,
    /// Attention not yet shown by a plain `clove prs` (--json never marks it seen).
    pub new: bool,
    /// The session most tied to the clone: the strongest link, then the latest.
    pub session: Option<PrSession>,
}

#[derive(Serialize)]
pub struct PrSession {
    pub source: String,
    pub id: String,
    pub title: String,
    pub link: &'static str,
    pub live: bool,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn same<T: Serialize>(typed: &T, old: serde_json::Value) -> String {
        let a = serde_json::to_string_pretty(typed).unwrap();
        assert_eq!(a, serde_json::to_string_pretty(&old).unwrap());
        a
    }

    fn golden() -> GoldenMeta {
        serde_json::from_value(json!({
            "generation": 3,
            "commit": "0123456789abcdef0123456789abcdef01234567",
            "base": "origin/main",
            "created_at": 1700000000,
            "timings": [{ "step": "fetch", "ms": 12.5 }],
            "steps": ["deps"],
            "dirty": false,
            "step_hashes": { "deps": "c1286bc695ee63d2" },
            "copied": [".env"]
        }))
        .unwrap()
    }

    #[test]
    fn error_is_one_line() {
        let e = Error {
            error: "no clone matches `x`".into(),
        };
        assert_eq!(
            serde_json::to_string(&e).unwrap(),
            json!({ "error": "no clone matches `x`" }).to_string()
        );
    }

    #[test]
    fn refresh_entries() {
        let meta = golden();
        let v = vec![
            RepoRefresh::Skipped {
                repo: "a".into(),
                skipped: "fresh".into(),
            },
            RepoRefresh::Golden {
                repo: "b".into(),
                golden: meta.clone(),
            },
            RepoRefresh::Failed {
                repo: "c".into(),
                error: "boom".into(),
            },
        ];
        let old = json!([
            { "repo": "a", "skipped": "fresh" },
            { "repo": "b", "golden": meta },
            { "repo": "c", "error": "boom" },
        ]);
        insta::assert_snapshot!(same(&v, old));
    }

    #[test]
    fn update_entries() {
        let conflict = Update::Conflict {
            base: "origin/main".into(),
            strategy: clove_core::update::Strategy::Rebase,
            files: vec!["a.txt".into()],
        };
        let v = vec![
            CloneUpdate::Aborted {
                clone: "a".into(),
                aborted: true,
            },
            CloneUpdate::Updated {
                clone: "b".into(),
                update: conflict.clone(),
            },
            CloneUpdate::Failed {
                clone: "c".into(),
                error: "`c` has no update in progress".into(),
            },
        ];
        let old = json!([
            { "clone": "a", "aborted": true },
            { "clone": "b", "update": conflict },
            { "clone": "c", "error": "`c` has no update in progress" },
        ]);
        insta::assert_snapshot!(same(&v, old));
    }

    #[test]
    fn remove_with_busy_clones() {
        let mut when_free = BTreeMap::new();
        when_free.insert("b".to_string(), vec!["zsh (pid 12)".to_string()]);
        let v = RemoveOut {
            removed: vec!["a".into()],
            when_free: when_free.clone(),
            trashed: vec!["a".into()],
            removed_worktrees: vec![PathBuf::from("/w/plain")],
            warnings: vec![],
        };
        let old = json!({
            "removed": ["a"],
            "when_free": when_free,
            "trashed": ["a"],
            "removed_worktrees": [PathBuf::from("/w/plain")],
        });
        insta::assert_snapshot!(same(&v, old));
    }

    #[test]
    fn small_objects() {
        let p = PathBuf::from("/w/app");
        same(&PathOut { path: &p }, json!({ "path": p }));
        same(&Dropped { dropped: "cp-1" }, json!({ "dropped": "cp-1" }));
        same(
            &Mounted {
                mounted: vec![p.clone()],
            },
            json!({ "mounted": vec![p.clone()] }),
        );
        same(
            &Unmounted {
                unmounted: vec![p.clone()],
            },
            json!({ "unmounted": [p] }),
        );
        same(
            &Unmounted {
                unmounted: vec!["a".to_string()],
            },
            json!({ "unmounted": ["a"] }),
        );
        let actions = vec!["remove stale lock".to_string()];
        same(
            &Gc {
                applied: false,
                actions: &actions,
            },
            json!({ "applied": false, "actions": actions }),
        );
        same(
            &Spare {
                spare: "Ready(1)".into(),
            },
            json!({ "spare": "Ready(1)" }),
        );
        same(&Deinit { deinit: "app" }, json!({ "deinit": "app" }));
        same(
            &ConfigSet {
                key: "base",
                value: "origin/dev".into(),
                path: p.clone(),
            },
            json!({ "key": "base", "value": "origin/dev", "path": p }),
        );
        same(
            &ConfigUnset {
                key: "base",
                removed: false,
                path: p.clone(),
            },
            json!({ "key": "base", "removed": false, "path": p }),
        );
        same(
            &Repo {
                name: "app",
                root: &p,
                summary: None,
            },
            json!({ "name": "app", "root": p, "summary": null }),
        );
        let stats = clove_core::stats::stats(&[], &[]);
        same(
            &RepoStats {
                repo: "app".into(),
                root: p.clone(),
                stats: stats.clone(),
                created: vec![],
                golden_builds: vec![],
            },
            json!({
                "repo": "app",
                "root": p,
                "stats": stats,
                "created": [],
                "golden_builds": [],
            }),
        );
    }

    #[test]
    fn hook_replies_are_one_line() {
        let p = PathBuf::from("/w/app");
        let check = HookCheck {
            managed: true,
            root: Some(&p),
        };
        assert_eq!(
            serde_json::to_string(&check).unwrap(),
            json!({ "managed": true, "root": p }).to_string()
        );
        let check = HookCheck {
            managed: false,
            root: None,
        };
        assert_eq!(
            serde_json::to_string(&check).unwrap(),
            json!({ "managed": false }).to_string()
        );
        assert_eq!(
            serde_json::to_string(&Directory { directory: &p }).unwrap(),
            json!({ "directory": p }).to_string()
        );
    }

    #[test]
    fn log_entry_appends_repo_and_restore() {
        let e: Removed = serde_json::from_value(json!({
            "at": 1700000000,
            "kind": "clone",
            "name": "feat-a",
            "path": "/w/app.clove/feat-a/app",
            "branch": "feat/a",
            "head": "0123456789abcdef0123456789abcdef01234567",
            "by": "auto-prune",
            "reason": "PR #12 merged",
            "branch_deleted": true
        }))
        .unwrap();
        let typed = LogEntry {
            removed: &e,
            repo: "app",
            restore: e.restore(),
            restore_clone: None,
        };
        let mut old = serde_json::to_value(&e).unwrap();
        old["repo"] = "app".into();
        old["restore"] = e.restore().into();
        old["restore_clone"] = serde_json::Value::Null;
        insta::assert_snapshot!(same(&typed, old));
    }

    #[test]
    fn diff_appends_files() {
        use clove_core::patch;
        let d = CloneDiff {
            base: "origin/main".into(),
            merge_base: "0123456789abcdef0123456789abcdef01234567".into(),
            patch: "diff --git a/pkg/a.txt b/pkg/a.txt\nindex 1..2 100644\n--- a/pkg/a.txt\n+++ b/pkg/a.txt\n@@ -1 +1 @@\n-a\n+b\ndiff --git a/Cargo.lock b/Cargo.lock\nindex 1..2 100644\n--- a/Cargo.lock\n+++ b/Cargo.lock\n@@ -1 +1 @@\n-x\n+y\n".into(),
            truncated: false,
            skipped: vec![],
            attrs: vec![],
            packages: vec![clove_core::diff::Package {
                dir: "pkg".into(),
                name: "pkg".into(),
                manifest: "package.json".into(),
            }],
        };
        let files = patch::parse(&d.patch);
        let typed = Diff {
            diff: &d,
            files: files
                .iter()
                .map(|f| DiffFile {
                    path: &f.path,
                    old_path: &f.old_path,
                    change: &f.change,
                    added: f.added,
                    removed: f.removed,
                    binary: f.binary,
                    fold: patch::fold(f, patch::attrs_of(&d, &f.path)),
                    group: patch::group_of(&f.path, &d.packages).0,
                })
                .collect(),
        };
        let list: Vec<_> = files
            .iter()
            .map(|f| {
                json!({
                    "path": f.path,
                    "old_path": f.old_path,
                    "change": f.change,
                    "added": f.added,
                    "removed": f.removed,
                    "binary": f.binary,
                    "fold": patch::fold(f, patch::attrs_of(&d, &f.path)),
                    "group": patch::group_of(&f.path, &d.packages).0,
                })
            })
            .collect();
        let mut old = serde_json::to_value(&d).unwrap();
        old["files"] = json!(list);
        insta::assert_snapshot!(same(&typed, old));
    }

    #[test]
    fn ps_stop() {
        let stopped = Stopped {
            stopped: vec![10],
            running: vec![11],
            refused: vec![],
            removed: vec!["a".into()],
        };
        let mut clones = BTreeMap::new();
        clones.insert("a".to_string(), stopped);
        let v = PsStop {
            clones: clones.clone(),
            not_found: vec![99],
        };
        insta::assert_snapshot!(same(&v, json!({ "clones": clones, "not_found": [99] })));
    }
}
