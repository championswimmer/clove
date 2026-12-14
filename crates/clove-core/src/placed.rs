//! Clones made with `clove new --path <dir>`: the clone's volume is mounted
//! at `<dir>` and its worktree is the volume's root, so `<dir>` is the
//! worktree git registers, not a link to one. Other clones keep the worktree
//! one level down, at `<mount>/<repo>`.

use crate::repo::Clove;
use anyhow::{Context, Result, bail};
use std::path::{Component, Path, PathBuf};

/// What a volume holds besides the worktree. Next to a placed clone's files,
/// so git is told to ignore them (see [`exclude`]).
pub(crate) const VOLUME_FILES: &[&str] = &[
    ".fseventsd",
    ".metadata_never_index",
    ".Trashes",
    ".TemporaryItems",
    ".Spotlight-V100",
    ".DocumentRevisions-V100",
    crate::ops::CLONE_ENV_FILE,
    // The test store's marker (backend::dir).
    ".clove-dir-store",
];

impl Clove {
    /// Where `--path <p>` puts a clone: `p` made absolute and resolved
    /// (symlinks of its existing part), so it matches what git and other
    /// tools compare against. Refuses a folder that is not empty.
    pub(crate) fn placed_target(&self, p: &Path) -> Result<PathBuf> {
        if self.shared_volume() {
            bail!(
                "--path works on macOS only for now: on Linux, clones are subvolumes of the repo's one volume"
            );
        }
        let at = resolve(p)?;
        if at.parent().is_none() {
            bail!("--path can't be the root folder");
        }
        if at.starts_with(&self.state) || at.starts_with(self.clone_root()) {
            bail!("--path {} is inside clove's own folders", at.display());
        }
        if self.root.starts_with(&at) {
            bail!("--path {} holds the main checkout", at.display());
        }
        match std::fs::read_dir(&at) {
            Ok(mut d) => {
                if d.next().is_some() {
                    bail!("{} is not empty", at.display());
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e).with_context(|| format!("read {}", at.display())),
        }
        Ok(at)
    }

    /// The clone mounted at `at`, if one is.
    pub(crate) fn placed_at(&self, at: &Path) -> Option<String> {
        self.clone_names()
            .ok()?
            .into_iter()
            .find(|n| self.clone_meta(n).ok().flatten().is_some_and(|m| m.mount == at))
    }
}

/// `p` absolute, `.` and `..` folded, and its longest existing ancestor
/// resolved (macOS temp folders sit behind /tmp -> /private/tmp).
pub(crate) fn resolve(p: &Path) -> Result<PathBuf> {
    let abs = if p.is_absolute() {
        p.to_path_buf()
    } else {
        std::env::current_dir()?.join(p)
    };
    let mut folded = PathBuf::new();
    for c in abs.components() {
        match c {
            Component::ParentDir => {
                folded.pop();
            }
            Component::CurDir => {}
            c => folded.push(c),
        }
    }
    let mut rest = vec![];
    let mut base = folded.as_path();
    loop {
        if let Ok(real) = base.canonicalize() {
            let mut out = real;
            out.extend(rest.iter().rev());
            return Ok(out);
        }
        match (base.file_name(), base.parent()) {
            (Some(n), Some(parent)) => {
                rest.push(n.to_os_string());
                base = parent;
            }
            _ => return Ok(folded),
        }
    }
}

/// After mounting: moves the worktree up from `<mount>/<repo>` to the
/// volume's root. Renames inside one volume, so it costs the same whatever
/// the worktree's size.
pub(crate) fn flatten(mount: &Path, repo: &str) -> Result<()> {
    let inner = mount.join(repo);
    if !inner.is_dir() {
        return Ok(());
    }
    for e in std::fs::read_dir(&inner)?.flatten() {
        let to = mount.join(e.file_name());
        if to.symlink_metadata().is_ok() {
            bail!("{} is in the volume already", to.display());
        }
        std::fs::rename(e.path(), &to).with_context(|| format!("move {} up", e.path().display()))?;
    }
    std::fs::remove_dir(&inner).with_context(|| format!("remove {}", inner.display()))
}

/// The reverse of [`flatten`], for a fork of a placed clone that lives in
/// the clone root like any other.
pub(crate) fn nest(mount: &Path, repo: &str) -> Result<()> {
    let inner = mount.join(repo);
    std::fs::create_dir(&inner).with_context(|| format!("create {}", inner.display()))?;
    for e in std::fs::read_dir(mount)?.flatten() {
        let n = e.file_name();
        if n == repo || VOLUME_FILES.iter().any(|v| n == *v) {
            continue;
        }
        std::fs::rename(e.path(), inner.join(&n))
            .with_context(|| format!("move {} down", e.path().display()))?;
    }
    Ok(())
}

/// A placed worktree with nothing in it but the volume's own files.
pub(crate) fn is_empty(wt: &Path) -> bool {
    match std::fs::read_dir(wt) {
        Ok(d) => d
            .flatten()
            .all(|e| VOLUME_FILES.iter().any(|v| e.file_name() == *v)),
        Err(_) => !wt.exists(),
    }
}

/// Adds the volume's files to the repo's `info/exclude`, anchored at the
/// top: they sit in a placed clone's worktree. Git has no per-worktree
/// exclude file, and these names never belong in a repo's root.
pub(crate) fn exclude(common_dir: &Path) -> Result<()> {
    let path = common_dir.join("info").join("exclude");
    let current = std::fs::read_to_string(&path).unwrap_or_default();
    let have: Vec<&str> = current.lines().map(str::trim).collect();
    let missing: Vec<String> = VOLUME_FILES
        .iter()
        .map(|f| format!("/{f}"))
        .filter(|l| !have.contains(&l.as_str()))
        .collect();
    if missing.is_empty() {
        return Ok(());
    }
    let mut body = current;
    if !body.is_empty() && !body.ends_with('\n') {
        body.push('\n');
    }
    body.push_str("# clove: volume files in clones made with --path\n");
    for l in missing {
        body.push_str(&l);
        body.push('\n');
    }
    std::fs::create_dir_all(common_dir.join("info"))?;
    crate::util::write_atomic(&path, body.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flatten_then_nest_round_trips() {
        let t = tempfile::tempdir().unwrap();
        let m = t.path();
        std::fs::create_dir_all(m.join("app/src")).unwrap();
        std::fs::write(m.join("app/.git"), "gitdir: x\n").unwrap();
        std::fs::write(m.join(".metadata_never_index"), "").unwrap();
        flatten(m, "app").unwrap();
        assert!(m.join("src").is_dir() && m.join(".git").is_file() && !m.join("app").exists());
        nest(m, "app").unwrap();
        assert!(m.join("app/src").is_dir() && m.join("app/.git").is_file());
        assert!(m.join(".metadata_never_index").is_file() && !m.join("src").exists());
    }

    #[test]
    fn excludes_are_added_once() {
        let t = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(t.path().join("info")).unwrap();
        std::fs::write(t.path().join("info/exclude"), "*.log").unwrap();
        exclude(t.path()).unwrap();
        exclude(t.path()).unwrap();
        let s = std::fs::read_to_string(t.path().join("info/exclude")).unwrap();
        assert!(s.starts_with("*.log\n# clove"));
        assert_eq!(s.matches("/.fseventsd\n").count(), 1);
    }

    #[test]
    fn resolves_missing_tails() {
        let t = tempfile::tempdir().unwrap();
        let real = t.path().canonicalize().unwrap();
        let p = t.path().join("a/../b/c");
        assert_eq!(resolve(&p).unwrap(), real.join("b/c"));
    }

    #[test]
    fn only_volume_files_count_as_empty() {
        let t = tempfile::tempdir().unwrap();
        std::fs::create_dir(t.path().join(".fseventsd")).unwrap();
        assert!(is_empty(t.path()));
        std::fs::write(t.path().join("x"), "").unwrap();
        assert!(!is_empty(t.path()));
        assert!(is_empty(&t.path().join("gone")));
    }
}
