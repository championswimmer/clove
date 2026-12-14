//! macOS: one APFS disk image per golden generation and per clone. A clone
//! is a `clonefile(2)` copy of the golden image file, mounted on its own.

use super::sys_macos::{detach, eject_unmounted, flush, is_mounted};
use super::{Backend, Store};
use crate::layout::Layout;
use crate::util::{allocated_bytes, clonefile, private_bytes, run};
use anyhow::{Context, Result, bail};
use std::path::{Path, PathBuf};
use std::process::Command;

pub(super) static ASIF: Image = Image(Backend::Asif);
pub(super) static SPARSE: Image = Image(Backend::Sparse);

pub(super) fn detect() -> Result<Backend> {
    // macOS 15 has `diskutil image` but not the ASIF format; check the help text.
    let asif = std::env::var("CLOVE_BACKEND")
        .map(|b| b != "sparse")
        .unwrap_or(true)
        && Command::new("diskutil")
            .args(["image", "create", "blank", "--help"])
            .output()
            .map(|o| o.status.success() && String::from_utf8_lossy(&o.stdout).contains("ASIF"))
            .unwrap_or(false);
    Ok(if asif { Backend::Asif } else { Backend::Sparse })
}

pub(super) struct Image(Backend);

impl Image {
    fn golden_image(&self, l: &Layout, g: u32) -> PathBuf {
        l.golden_gen_dir(g).join(self.0.file_name())
    }

    fn clone_image(&self, l: &Layout, name: &str) -> PathBuf {
        l.clone_dir(name).join(self.0.file_name())
    }

    fn checkpoint_image(&self, l: &Layout, name: &str, id: &str) -> PathBuf {
        l.checkpoint_dir(name, id).join(self.0.file_name())
    }

    /// The clone's image file, complete: flushed first when it is mounted.
    fn settled_clone_image(&self, l: &Layout, name: &str, mount: &Path) -> Result<PathBuf> {
        if is_mounted(mount) {
            flush(mount)?;
        }
        Ok(self.clone_image(l, name))
    }

    fn spare_image(&self, l: &Layout) -> PathBuf {
        l.spare_dir().join(self.0.file_name())
    }

    fn create(&self, path: &Path, size: &str, volume_name: &str) -> Result<()> {
        let existed = path.exists();
        retried(|| {
            let made = self.create_once(path, size, volume_name);
            if made.is_err() && !existed {
                let _ = std::fs::remove_file(path);
            }
            made
        })
    }

    fn create_once(&self, path: &Path, size: &str, volume_name: &str) -> Result<()> {
        match self.0 {
            Backend::Asif => run(Command::new("diskutil")
                .args([
                    "image",
                    "create",
                    "blank",
                    "--format",
                    "ASIF",
                    "--size",
                    size,
                    "--volumeName",
                    volume_name,
                    "--fs",
                    "APFS",
                ])
                .arg(path))?,
            _ => run(Command::new("hdiutil")
                .args(["create", "-type", "SPARSE", "-fs", "APFS"])
                .args(["-size", size, "-volname", volume_name])
                .arg(path))?,
        };
        Ok(())
    }

    fn attach(&self, image: &Path, mount_point: &Path) -> Result<()> {
        if is_mounted(mount_point) {
            return Ok(());
        }
        std::fs::create_dir_all(mount_point)
            .with_context(|| format!("create mount point {}", mount_point.display()))?;
        retried(|| self.attach_once(image, mount_point))
    }

    fn attach_once(&self, image: &Path, mount_point: &Path) -> Result<()> {
        if is_mounted(mount_point) {
            return Ok(());
        }
        eject_unmounted(image)?;
        match self.0 {
            Backend::Asif => run(Command::new("diskutil")
                .args(["image", "attach", "--nobrowse", "--mountPoint"])
                .arg(mount_point)
                .arg(image))?,
            _ => run(Command::new("hdiutil")
                .args(["attach", "-nobrowse", "-noautoopen", "-mountpoint"])
                .arg(mount_point)
                .arg(image))?,
        };
        if !is_mounted(mount_point) {
            bail!(
                "attached {} but nothing is mounted at {}",
                image.display(),
                mount_point.display()
            );
        }
        Ok(())
    }
}

/// hdiutil and `diskutil image` fail now and then while disk arbitration is
/// busy, mostly right after a detach (seen on CI runners): back off and try
/// again, and if it never works report every attempt, not just the last.
fn retried(f: impl FnMut() -> Result<()>) -> Result<()> {
    retried_with(&[500, 1500, 3000, 5000], f)
}

fn retried_with(waits_ms: &[u64], mut f: impl FnMut() -> Result<()>) -> Result<()> {
    let mut errors = Vec::new();
    for wait_ms in waits_ms.iter().map(Some).chain([None]) {
        match f() {
            Ok(()) => return Ok(()),
            Err(e) => errors.push(format!("{e:#}")),
        }
        if let Some(ms) = wait_ms {
            std::thread::sleep(std::time::Duration::from_millis(*ms));
        }
    }
    let last = errors.pop().unwrap_or_default();
    if errors.is_empty() {
        bail!("{last}");
    }
    bail!(
        "{last} (after {} earlier failures: {})",
        errors.len(),
        errors.join("; ")
    )
}

impl Store for Image {
    fn golden_mount(&self, l: &Layout) -> PathBuf {
        l.golden_mount()
    }

    fn golden_reset(&self, l: &Layout) -> Result<()> {
        detach(&l.golden_mount(), true)
    }

    fn golden_create(&self, l: &Layout, g: u32) -> Result<()> {
        self.create(
            &self.golden_image(l, g),
            &l.image_size,
            &format!("{}-clove", l.repo),
        )
    }

    fn golden_derive(&self, l: &Layout, from: u32, to: u32) -> Result<()> {
        clonefile(&self.golden_image(l, from), &self.golden_image(l, to))
    }

    fn golden_attach(&self, l: &Layout, g: u32) -> Result<()> {
        self.attach(&self.golden_image(l, g), &l.golden_mount())
    }

    fn golden_seal(&self, l: &Layout, _g: u32) -> Result<()> {
        detach(&l.golden_mount(), false)
    }

    fn golden_abort(&self, l: &Layout) {
        let _ = detach(&l.golden_mount(), true);
    }

    fn golden_stuck(&self, l: &Layout) -> bool {
        is_mounted(&l.golden_mount())
    }

    fn golden_drop(&self, _l: &Layout, _g: u32) -> Result<()> {
        Ok(())
    }

    fn golden_bytes(&self, l: &Layout, g: u32) -> u64 {
        allocated_bytes(&self.golden_image(l, g))
    }

    fn clone_create(&self, l: &Layout, g: u32, name: &str, _mount: &Path) -> Result<()> {
        clonefile(&self.golden_image(l, g), &self.clone_image(l, name))
    }

    fn clone_attach(&self, l: &Layout, name: &str, mount: &Path) -> Result<()> {
        self.attach(&self.clone_image(l, name), mount)
    }

    fn clone_detach(&self, _l: &Layout, _name: &str, mount: &Path, force: bool) -> Result<()> {
        detach(mount, force)
    }

    fn clone_delete(&self, _l: &Layout, _name: &str, _mount: &Path) -> Result<()> {
        Ok(())
    }

    fn clone_attached(&self, _l: &Layout, _name: &str, mount: &Path) -> bool {
        is_mounted(mount)
    }

    fn clone_bytes(&self, l: &Layout, name: &str, _mount: &Path) -> (u64, u64) {
        let image = self.clone_image(l, name);
        (allocated_bytes(&image), private_bytes(&image))
    }

    fn trash_bytes(&self, l: &Layout, id: &str) -> u64 {
        let clone = l.trash_entry(id).join("clone");
        let checkpoints: u64 = std::fs::read_dir(clone.join("checkpoints"))
            .map(|rd| {
                rd.flatten()
                    .map(|e| private_bytes(&e.path().join(self.0.file_name())))
                    .sum()
            })
            .unwrap_or(0);
        private_bytes(&clone.join(self.0.file_name())) + checkpoints
    }

    fn checkpoint_create(&self, l: &Layout, name: &str, mount: &Path, id: &str) -> Result<()> {
        let live = self.settled_clone_image(l, name, mount)?;
        clonefile(&live, &self.checkpoint_image(l, name, id))
    }

    // One image per clone: swap the image file while it is detached. The old
    // one stays aside until the checkpoint's copy is mounted, then goes.
    fn checkpoint_restore(&self, l: &Layout, name: &str, mount: &Path, id: &str, force: bool) -> Result<()> {
        let (live, saved) = (self.clone_image(l, name), self.checkpoint_image(l, name, id));
        if !saved.is_file() {
            bail!("checkpoint {id} has no image at {}", saved.display());
        }
        let aside = live.with_extension("rewinding");
        detach(mount, force)?;
        let _ = std::fs::remove_file(&aside);
        std::fs::rename(&live, &aside).with_context(|| format!("move {} aside", live.display()))?;
        let swapped = clonefile(&saved, &live).and_then(|()| self.attach(&live, mount));
        if let Err(e) = swapped {
            let _ = detach(mount, true);
            let _ = std::fs::remove_file(&live);
            let _ = std::fs::rename(&aside, &live);
            let _ = self.attach(&live, mount);
            return Err(e);
        }
        let _ = std::fs::remove_file(&aside);
        Ok(())
    }

    fn rewind_interrupted(&self, l: &Layout, name: &str, _mount: &Path) -> bool {
        let live = self.clone_image(l, name);
        !live.exists() && live.with_extension("rewinding").is_file()
    }

    fn rewind_undo(&self, l: &Layout, name: &str, _mount: &Path) -> Result<()> {
        let live = self.clone_image(l, name);
        let aside = live.with_extension("rewinding");
        std::fs::rename(&aside, &live).with_context(|| format!("move {} back", aside.display()))
    }

    fn checkpoint_rename(&self, _l: &Layout, _name: &str, _from: &str, _to: &str) -> Result<()> {
        Ok(())
    }

    fn checkpoint_delete(&self, _l: &Layout, _name: &str, _id: &str) -> Result<()> {
        Ok(())
    }

    fn checkpoint_bytes(&self, l: &Layout, name: &str, id: &str) -> u64 {
        private_bytes(&self.checkpoint_image(l, name, id))
    }

    fn clone_fork(
        &self,
        l: &Layout,
        from: &str,
        from_mount: &Path,
        to: &str,
        _to_mount: &Path,
    ) -> Result<()> {
        let live = self.settled_clone_image(l, from, from_mount)?;
        clonefile(&live, &self.clone_image(l, to))
    }

    fn spare_create(&self, l: &Layout, g: u32) -> Result<bool> {
        std::fs::create_dir_all(l.spare_dir())?;
        clonefile(&self.golden_image(l, g), &self.spare_image(l))?;
        Ok(true)
    }

    fn spare_attach(&self, l: &Layout) -> Result<()> {
        self.attach(&self.spare_image(l), &l.spare_mount())
    }

    fn spare_attached(&self, l: &Layout) -> bool {
        is_mounted(&l.spare_mount()) && self.spare_image(l).is_file()
    }

    // APFS lets a mounted volume's mount point be renamed, and the mount
    // table follows: the clone is mounted at its path without a new mount.
    fn spare_claim(&self, l: &Layout, name: &str, mount: &Path) -> Result<()> {
        let (image, to) = (self.spare_image(l), self.clone_image(l, name));
        if let Some(parent) = mount.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::rename(&image, &to).with_context(|| format!("move {}", image.display()))?;
        let moved = std::fs::rename(l.spare_mount(), mount)
            .with_context(|| format!("move the spare's mount point to {}", mount.display()));
        if moved.is_ok() && is_mounted(mount) {
            return Ok(());
        }
        if moved.is_ok() {
            let _ = std::fs::rename(mount, l.spare_mount());
        }
        let _ = std::fs::rename(&to, &image);
        moved?;
        bail!("the mount did not follow its renamed mount point")
    }

    fn spare_discard(&self, l: &Layout) -> Result<()> {
        detach(&l.spare_mount(), true)?;
        let _ = std::fs::remove_dir(l.spare_mount());
        match std::fs::remove_file(self.spare_image(l)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
            _ => Ok(()),
        }
    }

    fn unmount_volume(&self, _l: &Layout, _force: bool) -> Result<bool> {
        Ok(false)
    }

    fn deinit(&self, _l: &Layout) -> Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod retry_tests {
    use super::retried_with;

    #[test]
    fn retries_until_it_works_then_stops() {
        let mut calls = 0;
        assert!(
            retried_with(&[1, 1], || {
                calls += 1;
                if calls < 2 { anyhow::bail!("busy") } else { Ok(()) }
            })
            .is_ok()
        );
        assert_eq!(calls, 2);
    }

    #[test]
    fn gives_up_with_every_error() {
        let mut calls = 0;
        let err = retried_with(&[1, 1], || {
            calls += 1;
            anyhow::bail!("try {calls}")
        })
        .unwrap_err();
        assert_eq!(calls, 3);
        assert_eq!(err.to_string(), "try 3 (after 2 earlier failures: try 1; try 2)");
    }
}

#[cfg(test)]
mod remount_tests {
    use super::*;

    /// Something holding the image's disk while it is unmounted used to leave
    /// it attached, and attaching it again failed with "no mountable file
    /// systems" on macOS 15. `CLOVE_STRESS_N` sets the rounds (default 5).
    #[test]
    #[ignore = "attaches disk images; run with --ignored"]
    fn remount_after_a_held_detach() {
        let rounds: usize = std::env::var("CLOVE_STRESS_N")
            .ok()
            .and_then(|n| n.parse().ok())
            .unwrap_or(5);
        let tmp = tempfile::tempdir().unwrap();
        let t = tmp.path().canonicalize().unwrap();
        for store in [&SPARSE, &ASIF] {
            let image = t.join(store.0.file_name());
            if store.create(&image, "1g", "stress").is_err() {
                continue; // no ASIF before macOS 26
            }
            let mount = t.join("m");
            for round in 0..rounds {
                store.attach(&image, &mount).unwrap();
                std::fs::write(mount.join("f"), round.to_string()).unwrap();
                let dev = super::super::sys_macos::attached_dev(&image).unwrap();
                let hold = std::thread::spawn(move || {
                    let f = std::fs::File::open(dev);
                    std::thread::sleep(std::time::Duration::from_millis(1500));
                    drop(f);
                });
                std::thread::sleep(std::time::Duration::from_millis(200));
                detach(&mount, false).unwrap();
                assert_eq!(
                    super::super::sys_macos::attached_dev(&image),
                    None,
                    "round {round}"
                );
                hold.join().unwrap();
            }
            store.attach(&image, &mount).unwrap();
            assert_eq!(
                std::fs::read_to_string(mount.join("f")).unwrap(),
                (rounds - 1).to_string()
            );
            detach(&mount, true).unwrap();
        }
    }
}
