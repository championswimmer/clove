//! The background service: remount clones at login; refresh stale golden
//! images when a repo's base is fetched (FETCH_HEAD changes) and on a slow
//! timer otherwise; check the clones' PRs every minute. launchd agents on
//! macOS, systemd user units on Linux.

#[cfg(target_os = "macos")]
mod launchd;
#[cfg(target_os = "linux")]
mod systemd;

#[cfg(target_os = "macos")]
use launchd as platform;
pub use platform::installed;

/// The service's PR watcher is installed (it came after the first two
/// agents, so a service from an older clove lacks it until synced).
pub fn watches_prs() -> bool {
    !disabled() && platform::watches_prs()
}

/// Every agent or unit with whether it is installed, for `service status`.
pub fn status() -> Vec<(String, bool)> {
    let mut v = installed();
    v.push((platform::PRS_LABEL.to_string(), platform::watches_prs()));
    v
}
#[cfg(target_os = "linux")]
use systemd as platform;

use anyhow::{Context, Result};
use std::path::{Path, PathBuf};

/// `CLOVE_NO_SERVICE=1`: a dev or demo run (its own `CLOVE_HOME`, a debug
/// build) must not rewrite the real service, run the installed CLI, or brew.
pub fn disabled() -> bool {
    crate::util::env_flag("CLOVE_NO_SERVICE")
}

fn skip(what: &str) {
    eprintln!("clove: CLOVE_NO_SERVICE is set, skipping service {what}");
}

/// Installs (or rewrites) the agents. A no-op under `CLOVE_NO_SERVICE`.
pub fn install(every: u64) -> Result<Vec<PathBuf>> {
    if disabled() {
        skip("install");
        return Ok(vec![]);
    }
    platform::install(every)
}

/// The installed refresh agent's fallback interval in seconds; None when
/// the service isn't installed.
pub fn refresh_every() -> Option<u64> {
    platform::refresh_every()
}

/// Rewrites an installed service for the known repos. A no-op under `CLOVE_NO_SERVICE`.
pub fn sync() -> Result<bool> {
    if disabled() {
        skip("sync");
        return Ok(false);
    }
    platform::sync()
}

/// A no-op under `CLOVE_NO_SERVICE`.
pub fn uninstall() -> Result<Vec<PathBuf>> {
    if disabled() {
        skip("uninstall");
        return Ok(vec![]);
    }
    let removed = platform::uninstall()?;
    unstage();
    Ok(removed)
}

/// Default fallback poll, for repos nobody fetches in.
pub const DEFAULT_EVERY: u64 = 4 * 3600;

/// What `install` sets up, for prompts.
pub const AGENTS: &str = if cfg!(target_os = "macos") {
    "three launchd agents"
} else {
    "systemd user units"
};

/// The `clove` CLI the agents run. From the CLI that is itself. From the app,
/// whose binary takes no CLI arguments, it is the CLI on PATH or in the usual
/// Homebrew and cargo places.
pub fn cli_exe() -> Result<PathBuf> {
    if disabled() {
        anyhow::bail!("CLOVE_NO_SERVICE is set: not running the installed clove CLI");
    }
    let me = std::env::current_exe()?;
    // The service's own copy is not the installed CLI: it lags an upgrade
    // until the next sync.
    if me.file_name().is_some_and(|n| n == "clove") && !is_service_exe(&me) {
        return Ok(stable(&me));
    }
    let home = crate::util::home();
    crate::util::which("clove")
        .into_iter()
        .chain(
            [
                "/opt/homebrew/bin/clove",
                "/usr/local/bin/clove",
                "/home/linuxbrew/.linuxbrew/bin/clove",
            ]
            .map(PathBuf::from),
        )
        .chain([home.join(".cargo/bin/clove")])
        .find(|p| p.is_file())
        .map(|p| stable(&p))
        .context(
            "the service runs the clove CLI, and none was found: brew install pierre-borckmans/tap/clove",
        )
}

/// A path that survives upgrades: Homebrew's `<prefix>/bin/clove` link, not
/// the versioned `<prefix>/Cellar/clove/<version>/bin/clove` it points to,
/// which `brew upgrade` deletes.
fn stable(p: &Path) -> PathBuf {
    let real = p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
    if let Some(bin) = npm_binary(&real) {
        return bin;
    }
    let s = real.to_string_lossy();
    if let Some((prefix, _)) = s.split_once("/Cellar/clove/") {
        let link = Path::new(prefix).join("bin/clove");
        if link.is_file() {
            return link;
        }
    }
    real
}

/// npm puts a Node launcher on PATH. The CLI is the binary in the platform
/// package it starts, installed inside `@pborck/clove` or next to it.
fn npm_binary(launcher: &Path) -> Option<PathBuf> {
    let package = launcher.parent()?.parent()?;
    if !launcher.ends_with("bin/clove.js") || !package.ends_with("@pborck/clove") {
        return None;
    }
    let os = if cfg!(target_os = "macos") {
        "darwin"
    } else {
        "linux"
    };
    let arch = if cfg!(target_arch = "aarch64") {
        "arm64"
    } else {
        "x64"
    };
    let name = format!("clove-{os}-{arch}/bin/clove");
    [package.join("node_modules/@pborck"), package.parent()?.into()]
        .into_iter()
        .find_map(|dir| dir.join(&name).canonicalize().ok())
}

/// The copy of the CLI the agents run (macOS). macOS keys a bare binary's
/// folder grants (Documents, where repos often live) on its path, and
/// Homebrew's real path changes with every version, so the agents run this
/// fixed copy instead and the grant carries over (the signature's identifier
/// and team are the same in every release).
pub fn service_exe() -> PathBuf {
    crate::state_home().join("bin/clove")
}

/// Where the copy came from, to notice an upgrade made without a sync.
fn source_note() -> PathBuf {
    crate::state_home().join("bin/clove.source")
}

/// What [`source_note`] records about the CLI: its path, size and mtime.
/// Homebrew puts each version at a new path, but npm and `cargo install`
/// replace the binary in place, so the path alone misses their upgrades.
fn fingerprint(src: &Path) -> String {
    let path = src.to_string_lossy();
    let Ok(meta) = std::fs::metadata(src) else {
        return path.into_owned();
    };
    let mtime = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_nanos());
    format!("{path}\n{} {mtime}", meta.len())
}

fn is_service_exe(p: &Path) -> bool {
    let canon = |p: &Path| p.canonicalize().ok();
    canon(p).is_some_and(|me| Some(me) == canon(&service_exe()))
}

/// Copies the installed CLI to [`service_exe`] when it changed, and returns
/// the copy's path.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn stage_exe() -> Result<PathBuf> {
    let src = cli_exe()?.canonicalize()?;
    stage(&src, &service_exe(), &source_note())?;
    Ok(service_exe())
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn stage(src: &Path, dst: &Path, note: &Path) -> Result<()> {
    let print = fingerprint(src);
    let same = std::fs::read_to_string(note).is_ok_and(|n| n.trim() == print);
    if same && dst.is_file() {
        return Ok(());
    }
    std::fs::create_dir_all(dst.parent().context("service bin dir")?)?;
    // A new file renamed into place: the old copy may be running, and
    // rewriting a running binary in place gets it killed.
    let tmp = dst.with_extension("new");
    std::fs::copy(src, &tmp).with_context(|| format!("copy {}", src.display()))?;
    std::fs::rename(&tmp, dst)?;
    std::fs::write(note, print.as_bytes())?;
    Ok(())
}

/// The installed service is behind the installed CLI: it lacks the PR
/// watcher, or runs something other than a current copy of the CLI (it was
/// written by an older clove, which ran Homebrew's link), or the CLI was
/// upgraded since without a sync (plain `brew upgrade`, or an older
/// clove's `upgrade`, whose sync ran its own old code). Agents check this
/// and have the new CLI resync once they exit.
pub fn stale() -> bool {
    if disabled() || !installed().iter().all(|(_, on)| *on) {
        return false;
    }
    let Some(src) = cli_exe().ok().and_then(|p| p.canonicalize().ok()) else {
        return false;
    };
    let note = std::fs::read_to_string(source_note()).ok();
    needs_sync(
        platform::watches_prs(),
        platform::runs(&service_exe()),
        note.as_deref(),
        &fingerprint(&src),
    )
}

/// [`stale`] on its inputs: whether the PR watcher is installed (it came
/// after the first two agents), whether the agents run the copy (None where
/// there is no copy, on Linux), what the copy was made from, and the
/// [`fingerprint`] of the CLI now.
fn needs_sync(prs: bool, runs_copy: Option<bool>, note: Option<&str>, src: &str) -> bool {
    if !prs {
        return true;
    }
    match runs_copy {
        None => false,
        Some(false) => true,
        Some(true) => note.map(str::trim) != Some(src),
    }
}

/// Removes the copy and its note.
fn unstage() {
    let _ = std::fs::remove_file(service_exe());
    let _ = std::fs::remove_file(source_note());
}

/// FETCH_HEAD of every repo clove knows: git rewrites it on each fetch and pull.
fn watch_paths() -> Vec<PathBuf> {
    crate::known_repos()
        .into_iter()
        .filter_map(|r| crate::Clove::open(&r.root).ok())
        .map(|c| c.common_dir.join("FETCH_HEAD"))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn needs_sync_on_an_old_service_or_an_upgraded_cli() {
        let v30 = "/opt/homebrew/Cellar/clove/0.1.30/bin/clove\n10 1";
        let v31 = "/opt/homebrew/Cellar/clove/0.1.31/bin/clove\n10 2";
        let note = Some("/opt/homebrew/Cellar/clove/0.1.30/bin/clove\n10 1\n");
        assert!(
            needs_sync(true, Some(false), None, v31),
            "agents written by an older clove"
        );
        assert!(!needs_sync(true, Some(true), note, v30), "copy is current");
        assert!(
            needs_sync(true, Some(true), note, v31),
            "brew upgrade without a sync"
        );
        assert!(needs_sync(true, Some(true), None, v30), "copy with no note");
        let npm = "/n/@pborck/clove-darwin-arm64/bin/clove";
        assert!(
            needs_sync(true, Some(true), Some(npm), &format!("{npm}\n10 2")),
            "note from before the size and mtime, or npm upgrade in place"
        );
        assert!(!needs_sync(true, None, None, v31), "no copy on this platform");
        assert!(needs_sync(false, Some(true), note, v30), "no PR watcher yet");
        assert!(needs_sync(false, None, None, v31), "no PR watcher yet, on Linux");
    }

    #[test]
    fn stable_follows_the_npm_launcher_to_the_native_binary() {
        let t = tempfile::tempdir().unwrap();
        let root = t.path().canonicalize().unwrap();
        let os = if cfg!(target_os = "macos") {
            "darwin"
        } else {
            "linux"
        };
        let arch = if cfg!(target_arch = "aarch64") {
            "arm64"
        } else {
            "x64"
        };
        let file = |p: PathBuf| {
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(&p, "").unwrap();
            p
        };
        // Nested in the package, and hoisted next to it.
        for (prefix, deps) in [
            ("nested", "nested/@pborck/clove/node_modules/@pborck"),
            ("hoisted", "hoisted/@pborck"),
        ] {
            let launcher = file(root.join(prefix).join("@pborck/clove/bin/clove.js"));
            assert_eq!(stable(&launcher), launcher, "platform package missing");
            let native = file(root.join(deps).join(format!("clove-{os}-{arch}/bin/clove")));
            let on_path = root.join(prefix).join("clove");
            std::os::unix::fs::symlink(&launcher, &on_path).unwrap();
            assert_eq!(stable(&on_path), native);
        }
        let other = file(root.join("elsewhere/bin/clove.js"));
        assert_eq!(stable(&other), other);
    }

    #[test]
    fn stage_copies_once_per_source_and_replaces_by_rename() {
        let t = tempfile::tempdir().unwrap();
        let (src, dst, note) = (
            t.path().join("v1"),
            t.path().join("bin/clove"),
            t.path().join("bin/clove.source"),
        );
        std::fs::write(&src, "one").unwrap();
        stage(&src, &dst, &note).unwrap();
        assert_eq!(std::fs::read_to_string(&dst).unwrap(), "one");
        assert_eq!(std::fs::read_to_string(&note).unwrap(), fingerprint(&src));
        // Same source, unchanged: left alone.
        let ino = |p: &Path| std::os::unix::fs::MetadataExt::ino(&std::fs::metadata(p).unwrap());
        let before = ino(&dst);
        stage(&src, &dst, &note).unwrap();
        assert_eq!(ino(&dst), before);
        // Same source upgraded in place (npm, cargo install): copied again.
        std::fs::write(&src, "one!").unwrap();
        stage(&src, &dst, &note).unwrap();
        assert_eq!(std::fs::read_to_string(&dst).unwrap(), "one!");
        let before = ino(&dst);
        // A new source lands as a new file, so a running copy keeps its pages.
        let v2 = t.path().join("v2");
        std::fs::write(&v2, "two").unwrap();
        stage(&v2, &dst, &note).unwrap();
        assert_eq!(std::fs::read_to_string(&dst).unwrap(), "two");
        assert_ne!(ino(&dst), before);
        assert!(!dst.with_extension("new").exists());
    }

    #[test]
    fn a_homebrew_install_runs_through_the_bin_link() {
        let t = tempfile::tempdir().unwrap();
        let cellar = t.path().join("Cellar/clove/0.1.14/bin");
        std::fs::create_dir_all(&cellar).unwrap();
        std::fs::write(cellar.join("clove"), "").unwrap();
        std::fs::create_dir_all(t.path().join("bin")).unwrap();
        std::os::unix::fs::symlink(cellar.join("clove"), t.path().join("bin/clove")).unwrap();
        let link = t.path().canonicalize().unwrap().join("bin/clove");
        assert_eq!(stable(&cellar.join("clove")), link);
        assert_eq!(stable(&t.path().join("bin/clove")), link);
        // Anything else stays where it is.
        let other = t.path().join("dev/clove");
        std::fs::create_dir_all(other.parent().unwrap()).unwrap();
        std::fs::write(&other, "").unwrap();
        assert_eq!(stable(&other), other.canonicalize().unwrap());
    }
}
