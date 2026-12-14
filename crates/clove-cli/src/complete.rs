//! Dynamic completion candidates, computed from the repo in the current directory.

use clap_complete::engine::CompletionCandidate;
use clove_core::Clove;
use std::ffi::OsStr;

fn repo() -> Option<Clove> {
    Clove::discover(&std::env::current_dir().ok()?).ok()
}

pub fn clones(current: &OsStr) -> Vec<CompletionCandidate> {
    let prefix = current.to_string_lossy();
    let Some(c) = repo() else { return vec![] };
    c.list(false)
        .unwrap_or_default()
        .into_iter()
        .filter(|i| i.name.starts_with(prefix.as_ref()))
        .map(|i| {
            let help = match (&i.branch, i.mounted) {
                (Some(b), true) => b.clone(),
                (Some(b), false) => format!("{b} (unmounted)"),
                (None, _) => "detached".into(),
            };
            CompletionCandidate::new(i.name).help(Some(help.into()))
        })
        .collect()
}

/// Existing groups, then suggested ones.
pub fn groups(current: &OsStr) -> Vec<CompletionCandidate> {
    let prefix = current.to_string_lossy();
    let Some(g) = repo().and_then(|c| c.clone_groups().ok()) else {
        return vec![];
    };
    let have = g.groups.into_iter().map(|g| {
        let n = g.clones.len();
        (g.name, format!("{n} clone{}", if n == 1 { "" } else { "s" }))
    });
    let offered = g
        .suggestions
        .into_iter()
        .filter(|s| !s.existing)
        .map(|s| (s.name, "suggested".to_string()));
    have.chain(offered)
        .filter(|(n, _)| n.starts_with(prefix.as_ref()))
        .map(|(n, help)| CompletionCandidate::new(n).help(Some(help.into())))
        .collect()
}

/// `clove group` takes clones, then a group.
pub fn clones_and_groups(current: &OsStr) -> Vec<CompletionCandidate> {
    let mut v = clones(current);
    v.extend(groups(current));
    v
}

/// Managed repos by name, in the user's order.
pub fn repos(current: &OsStr) -> Vec<CompletionCandidate> {
    let prefix = current.to_string_lossy();
    clove_core::known_repos()
        .into_iter()
        .filter(|r| r.name.starts_with(prefix.as_ref()))
        .map(|r| CompletionCandidate::new(r.name))
        .collect()
}

/// Removed clones in the trash, newest first.
pub fn trashed(current: &OsStr) -> Vec<CompletionCandidate> {
    let prefix = current.to_string_lossy();
    let Some(c) = repo() else { return vec![] };
    c.trash_entries()
        .into_iter()
        .filter(|t| t.name.starts_with(prefix.as_ref()))
        .map(|t| CompletionCandidate::new(t.name).help(Some(t.by.label().into())))
        .collect()
}

/// Plain git worktrees (not clones), by folder name.
pub fn worktrees(current: &OsStr) -> Vec<CompletionCandidate> {
    let prefix = current.to_string_lossy();
    let Some(c) = repo() else { return vec![] };
    c.other_worktrees(false)
        .unwrap_or_default()
        .into_iter()
        .filter(|w| w.name.starts_with(prefix.as_ref()))
        .map(|w| {
            let help = w.branch.unwrap_or_else(|| "detached".into());
            CompletionCandidate::new(w.name).help(Some(format!("{help} (git worktree)").into()))
        })
        .collect()
}

/// Clones, then plain git worktrees: what `clove rm` takes.
pub fn removable(current: &OsStr) -> Vec<CompletionCandidate> {
    let mut v = clones(current);
    v.extend(worktrees(current));
    v
}

/// Existing branches worth a clone: the same list the TUI and app offer
/// (no base, no agent scaffolding, nothing merged or checked out elsewhere).
pub fn branches(current: &OsStr) -> Vec<CompletionCandidate> {
    let prefix = current.to_string_lossy();
    let Some(c) = repo() else { return vec![] };
    c.branch_candidates()
        .into_iter()
        .filter(|b| b.name.starts_with(prefix.as_ref()))
        .take(200)
        .map(|b| {
            let help = if b.remote { "on origin" } else { "local" };
            CompletionCandidate::new(b.name).help(Some(help.into()))
        })
        .collect()
}

pub fn refs(current: &OsStr) -> Vec<CompletionCandidate> {
    let prefix = current.to_string_lossy();
    let Some(c) = repo() else { return vec![] };
    clove_core::git::out(
        &c.root,
        &[
            "for-each-ref",
            "--format=%(refname:short)",
            "refs/heads",
            "refs/remotes",
            "refs/tags",
        ],
    )
    .unwrap_or_default()
    .lines()
    .filter(|r| r.starts_with(prefix.as_ref()))
    .take(300)
    .map(CompletionCandidate::new)
    .collect()
}
