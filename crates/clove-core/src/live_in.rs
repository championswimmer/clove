//! `clone_root` ("live in") on Linux. The repo's one volume mounts once, and
//! where it mounted is where clones live from then on (`state/mount`, see
//! `Layout::clone_root`): udisks picks /run/media/... whatever the config says,
//! and changing `clone_root` later moves nothing. This says so wherever the
//! setting shows, and refuses a folder the mount would cover. macOS mounts each
//! clone on its own, inside the folder, so none of this applies there.

use crate::repo::Clove;
use crate::settings::{self, FieldState, Layer};
use anyhow::{Context, Result, bail};
use serde::Serialize;
use std::path::{Path, PathBuf};

/// Clones live somewhere other than `clone_root` says.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LiveInDrift {
    /// `clone_root` as configured.
    pub configured: PathBuf,
    /// Where the repo's volume mounted, so where clones are.
    pub actual: PathBuf,
    /// How to move the clones to `configured`.
    pub fix: String,
    /// Where /etc/fstab mounts the repo's image; None without a line.
    /// [`Clove::move_live_in`] works when it is None or `configured`.
    pub fstab_at: Option<PathBuf>,
}

impl LiveInDrift {
    /// One line for the UIs: where clones are, and how to move them.
    pub fn message(&self) -> String {
        format!(
            "clones live in {}, where the repo's volume first mounted, not in {}. To move them: {}",
            self.actual.display(),
            self.configured.display(),
            self.fix
        )
    }
}

impl Clove {
    /// Linux: where clones live when `clone_root` names another folder.
    pub fn live_in_drift(&self) -> Option<LiveInDrift> {
        if !self.shared_volume() {
            return None;
        }
        #[cfg(target_os = "linux")]
        {
            let actual = self.recorded_mount()?;
            let image = crate::backend::btrfs::image_path(&self.layout());
            let fstab = crate::backend::btrfs::fstab_target(&image);
            drift(&self.config.clone_root, &actual, fstab.as_deref())
        }
        #[cfg(not(target_os = "linux"))]
        None
    }

    /// Moves the clones to `clone_root` after they drifted: removes every
    /// clone and the golden image (`deinit --all`), then builds it again
    /// (`init`), so the volume mounts where /etc/fstab says. Refuses, before
    /// removing anything, while /etc/fstab has no line mounting the image at
    /// `clone_root` (udisks would pick /run/media again), and while a clone
    /// holds uncommitted or unpushed work or is in use.
    pub fn move_live_in(&self, r: &dyn crate::Reporter) -> Result<crate::GoldenMeta> {
        let Some(d) = self.live_in_drift() else {
            bail!("clones already live in {}", self.clone_root().display());
        };
        if let Some(plan) = self.fstab_plan() {
            bail!(crate::fstab::FstabNotAdded {
                why: format!(
                    "add the /etc/fstab line that mounts the volume at {} first; without it, udisks picks /run/media again",
                    d.configured.display()
                ),
                command: plan.command,
            });
        }
        if d.fstab_at.as_ref() != Some(&d.configured) {
            bail!("can't move the clones yet: {}", d.fix);
        }
        let plan = self.deinit_plan()?;
        let risky = plan.needs_force();
        if !risky.is_empty() {
            let mut msg = format!(
                "can't move the clones: moving deletes them, and {} would lose work or {} in use:",
                risky.len(),
                if risky.len() == 1 { "is" } else { "are" }
            );
            for c in &risky {
                msg.push_str(&format!("\n  {}: {}", c.name, c.risk().unwrap_or_default()));
            }
            msg.push_str("\ncommit and push it, or remove those clones, then move");
            bail!(msg);
        }
        self.deinit_all(false, r)?;
        Clove::open(&self.root)?.init(r)
    }

    /// Linux: why the repo's volume can't mount at `dir`, if it can't.
    pub fn live_in_problem(&self, dir: &Path) -> Option<String> {
        if !self.shared_volume() {
            return None;
        }
        let current = self.clone_root() == dir && crate::backend::is_mounted(dir);
        covered(dir, &self.root, current)
    }

    /// Every setting with its value per layer ([`settings::fields`]), with a
    /// note on `clone_root` when clones live elsewhere.
    pub fn setting_fields(&self) -> Result<Vec<FieldState>> {
        let mut fields = settings::fields(&self.root, &self.name, &self.config)?;
        if let Some(d) = self.live_in_drift()
            && let Some(f) = fields.iter_mut().find(|f| f.field.key == "clone_root")
        {
            f.note = Some(d.message());
        }
        Ok(fields)
    }

    /// [`settings::set`], refusing on Linux a `clone_root` the repo's volume
    /// would mount over; the file is then left as it was.
    pub fn set_setting(&self, layer: Layer, key: &str, input: &str) -> Result<String> {
        settings::check_layer(layer, key)?;
        self.guard_live_in(layer, key, |p| settings::set(p, key, input))
    }

    /// [`settings::unset`], with the same check as [`Clove::set_setting`].
    pub fn unset_setting(&self, layer: Layer, key: &str) -> Result<bool> {
        self.guard_live_in(layer, key, |p| settings::unset(p, key))
    }

    fn guard_live_in<T>(&self, layer: Layer, key: &str, write: impl FnOnce(&Path) -> Result<T>) -> Result<T> {
        let path = layer.path(&self.root, &self.name);
        // `settings` writes through a symlinked config file; so does the restore.
        let real = std::fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
        let before = std::fs::read(&real).ok();
        let out = write(&path)?;
        if key != "clone_root" {
            return Ok(out);
        }
        let Some(why) = Clove::open(&self.root)
            .ok()
            .and_then(|c| c.live_in_problem(&c.config.clone_root))
        else {
            return Ok(out);
        };
        match before {
            Some(b) => crate::util::write_atomic(&real, &b),
            None => std::fs::remove_file(&real).or_else(|e| match e.kind() {
                std::io::ErrorKind::NotFound => Ok(()),
                _ => Err(e.into()),
            }),
        }
        .with_context(|| format!("restore {}", real.display()))?;
        bail!("{why}")
    }
}

/// The note to show after writing `key` in the repo at `root`, from its
/// config as it is now: on Linux, where clones live when `clone_root` changed.
pub fn note_after_write(root: &Path, key: &str) -> Option<String> {
    if key != "clone_root" {
        return None;
    }
    Clove::open(root).ok()?.live_in_drift().map(|d| d.message())
}

/// Why `dir` can't take the repo's volume: the mount would hide what is
/// there. `current`: the volume is mounted at `dir` already.
pub(crate) fn covered(dir: &Path, repo_root: &Path, current: bool) -> Option<String> {
    if current {
        return None;
    }
    let what = if repo_root.starts_with(dir) {
        "holds the main checkout"
    } else if std::fs::read_dir(dir).is_ok_and(|mut d| d.next().is_some()) {
        "is not empty"
    } else {
        return None;
    };
    Some(format!(
        "{} {what}: on Linux clove mounts the repo's volume over that folder, which would hide its files. \
         Pick an empty folder of its own, e.g. {}",
        dir.display(),
        dir.join("clones").display()
    ))
}

/// `fstab`: where /etc/fstab mounts the image, if it has a line for it.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(crate) fn drift(configured: &Path, actual: &Path, fstab: Option<&Path>) -> Option<LiveInDrift> {
    if configured == actual {
        return None;
    }
    let recreate = "`clove deinit --all` (it deletes the clones: push their work first), then `clove init`";
    let fix = match fstab {
        Some(at) if at == configured => format!("{recreate}; /etc/fstab already mounts the volume there"),
        Some(at) => format!(
            "change the mount point of the image's /etc/fstab line from {} to {}, then {recreate}",
            at.display(),
            configured.display()
        ),
        None => format!(
            "{recreate} in a terminal and accept the /etc/fstab line it offers; without it, udisks picks /run/media again"
        ),
    };
    Some(LiveInDrift {
        configured: configured.to_path_buf(),
        actual: actual.to_path_buf(),
        fix,
        fstab_at: fstab.map(Path::to_path_buf),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_holding_the_checkout_is_refused() {
        let t = tempfile::tempdir().unwrap();
        let root = t.path().join("logchimp/master");
        std::fs::create_dir_all(&root).unwrap();
        let why = covered(&t.path().join("logchimp"), &root, false).unwrap();
        assert!(why.contains("holds the main checkout"), "{why}");
        assert!(why.contains("logchimp/clones"), "{why}");
        assert!(covered(t.path(), &root, false).unwrap().contains("main checkout"));
    }

    #[test]
    fn a_folder_with_files_is_refused_unless_the_volume_is_there() {
        let t = tempfile::tempdir().unwrap();
        let dir = t.path().join("clones");
        let root = t.path().join("app");
        assert_eq!(covered(&dir, &root, false), None, "missing folder");
        std::fs::create_dir(&dir).unwrap();
        assert_eq!(covered(&dir, &root, false), None, "empty folder");
        std::fs::write(dir.join("notes.txt"), "x").unwrap();
        assert!(covered(&dir, &root, false).unwrap().contains("is not empty"));
        assert_eq!(covered(&dir, &root, true), None, "the volume's own files");
    }

    #[test]
    fn drift_says_where_clones_are_and_how_to_move_them() {
        let want = Path::new("/home/u/code/clones");
        let udisks = Path::new("/run/media/u/clove-app-1");
        assert_eq!(drift(want, want, None), None);

        let d = drift(want, udisks, None).unwrap();
        assert_eq!(d.actual, udisks);
        assert_eq!(d.fstab_at, None);
        let m = d.message();
        assert!(m.starts_with("clones live in /run/media/u/clove-app-1"), "{m}");
        assert!(m.contains("not in /home/u/code/clones"), "{m}");
        assert!(
            m.contains("clove deinit --all") && m.contains("/etc/fstab line"),
            "{m}"
        );

        let elsewhere = drift(want, udisks, Some(Path::new("/home/u/old"))).unwrap();
        assert!(
            elsewhere.fix.contains("from /home/u/old to /home/u/code/clones"),
            "{}",
            elsewhere.fix
        );
        assert_eq!(elsewhere.fstab_at.as_deref(), Some(Path::new("/home/u/old")));
        let there = drift(want, udisks, Some(want)).unwrap();
        assert!(
            there.fix.contains("already mounts the volume there"),
            "{}",
            there.fix
        );
    }
}
