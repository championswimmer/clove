//! The order repos are listed in: the user's choice, kept in
//! `<state home>/repo-order.json` as repo roots, so the CLI, the TUI and the
//! app agree. Repos it doesn't name (added since) come after, by name.

use crate::repo::{RepoRecord, known_repos_in, read_json, state_home, write_json};
use anyhow::{Result, bail};
use std::path::{Path, PathBuf};

const FILE: &str = "repo-order.json";

pub(crate) fn saved(home: &Path) -> Vec<PathBuf> {
    read_json(&home.join(FILE)).ok().flatten().unwrap_or_default()
}

/// `items` in the `saved` order; the ones it doesn't name after, as they came.
pub fn arrange<T>(items: Vec<T>, saved: &[PathBuf], root: impl Fn(&T) -> &Path) -> Vec<T> {
    let mut rest: Vec<Option<T>> = items.into_iter().map(Some).collect();
    let mut out = Vec::with_capacity(rest.len());
    for s in saved {
        if let Some(slot) = rest.iter_mut().find(|t| t.as_ref().is_some_and(|t| root(t) == s)) {
            out.extend(slot.take());
        }
    }
    out.extend(rest.into_iter().flatten());
    out
}

/// `order` with `root` moved to `index` (past the end: last).
pub fn moved(order: &[PathBuf], root: &Path, index: usize) -> Option<Vec<PathBuf>> {
    let from = order.iter().position(|r| r == root)?;
    let mut v = order.to_vec();
    let r = v.remove(from);
    v.insert(index.min(v.len()), r);
    Some(v)
}

/// Lists `roots` first, in that order, and the other repos after them as they
/// are now; roots clove doesn't manage are skipped. Returns every repo in the
/// new order.
pub fn set(roots: &[PathBuf]) -> Result<Vec<RepoRecord>> {
    set_in(&state_home(), roots)
}

/// Moves one repo to `index` (0 is first). Returns every repo in the new order.
pub fn move_to(root: &Path, index: usize) -> Result<Vec<RepoRecord>> {
    move_in(&state_home(), root, index)
}

pub(crate) fn set_in(home: &Path, roots: &[PathBuf]) -> Result<Vec<RepoRecord>> {
    let repos = known_repos_in(home);
    let wanted: Vec<PathBuf> = roots.iter().filter_map(|r| resolve(&repos, r).ok()).collect();
    let repos = arrange(repos, &wanted, |r| &r.root);
    // Saving every known root, not just `roots`, drops the ones since removed.
    let all: Vec<&Path> = repos.iter().map(|r| r.root.as_path()).collect();
    write_json(&home.join(FILE), &all)?;
    Ok(repos)
}

pub(crate) fn move_in(home: &Path, root: &Path, index: usize) -> Result<Vec<RepoRecord>> {
    let repos = known_repos_in(home);
    let root = resolve(&repos, root)?;
    let order: Vec<PathBuf> = repos.into_iter().map(|r| r.root).collect();
    let order = moved(&order, &root, index).unwrap_or(order);
    set_in(home, &order)
}

/// The known root `p` names, also through a symlink.
fn resolve(repos: &[RepoRecord], p: &Path) -> Result<PathBuf> {
    if let Some(r) = repos.iter().find(|r| r.root == p) {
        return Ok(r.root.clone());
    }
    let canon = p.canonicalize().ok();
    match repos
        .iter()
        .find(|r| canon.is_some() && r.root.canonicalize().ok() == canon)
    {
        Some(r) => Ok(r.root.clone()),
        None => bail!("clove doesn't manage {}", p.display()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::Backend;

    fn p(s: &str) -> PathBuf {
        PathBuf::from(s)
    }

    fn arranged(items: &[&str], saved: &[&str]) -> Vec<String> {
        let items: Vec<PathBuf> = items.iter().map(|s| p(s)).collect();
        let saved: Vec<PathBuf> = saved.iter().map(|s| p(s)).collect();
        arrange(items, &saved, |r| r.as_path())
            .into_iter()
            .map(|r| r.to_string_lossy().into_owned())
            .collect()
    }

    #[test]
    fn saved_order_first_then_new_repos_as_they_came() {
        assert_eq!(arranged(&["/a", "/b", "/c"], &["/c", "/a"]), ["/c", "/a", "/b"]);
        assert_eq!(arranged(&["/a", "/b"], &[]), ["/a", "/b"]);
    }

    #[test]
    fn removed_repos_drop_out() {
        assert_eq!(arranged(&["/a", "/b"], &["/gone", "/b", "/a"]), ["/b", "/a"]);
        assert_eq!(arranged(&[], &["/gone"]), Vec::<String>::new());
    }

    #[test]
    fn moved_clamps_and_ignores_unknown_roots() {
        let order = [p("/a"), p("/b"), p("/c")];
        assert_eq!(moved(&order, &p("/c"), 0), Some(vec![p("/c"), p("/a"), p("/b")]));
        assert_eq!(moved(&order, &p("/a"), 1), Some(vec![p("/b"), p("/a"), p("/c")]));
        assert_eq!(moved(&order, &p("/a"), 99), Some(vec![p("/b"), p("/c"), p("/a")]));
        assert_eq!(moved(&order, &p("/x"), 0), None);
    }

    fn register(home: &Path, name: &str) -> PathBuf {
        let root = home.join("src").join(name);
        let rec = RepoRecord {
            root: root.clone(),
            name: name.into(),
            backend: Backend::Dir,
            golden_admin: "golden".into(),
            created_at: 0,
        };
        write_json(&home.join("repos").join(name).join("repo.json"), &rec).unwrap();
        root
    }

    fn names(v: &[RepoRecord]) -> Vec<&str> {
        v.iter().map(|r| r.name.as_str()).collect()
    }

    #[test]
    fn known_repos_follow_the_saved_order_and_saves_forget_removed_repos() {
        let home = tempfile::tempdir().unwrap();
        let home = home.path();
        let a = register(home, "a");
        let b = register(home, "b");
        let c = register(home, "c");
        assert_eq!(names(&known_repos_in(home)), ["a", "b", "c"]);

        assert_eq!(names(&move_in(home, &c, 0).unwrap()), ["c", "a", "b"]);
        assert_eq!(names(&known_repos_in(home)), ["c", "a", "b"]);

        // A repo added later goes last.
        register(home, "0new");
        assert_eq!(names(&known_repos_in(home)), ["c", "a", "b", "0new"]);

        std::fs::remove_dir_all(home.join("repos/a")).unwrap();
        assert_eq!(
            names(&set_in(home, std::slice::from_ref(&b)).unwrap()),
            ["b", "c", "0new"]
        );
        assert!(!saved(home).contains(&a));
        assert_eq!(
            names(&set_in(home, &[home.join("nope"), c]).unwrap()),
            ["c", "b", "0new"]
        );
        assert!(move_in(home, &home.join("nope"), 0).is_err());
    }
}
