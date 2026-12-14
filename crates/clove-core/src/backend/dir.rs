//! Tests only: a `Store` of plain folders, so the operations run end to end
//! on any OS without disk images, btrfs or root. A generation, clone or
//! checkpoint is a `tree/` folder in its state dir, copied where the real
//! backends clone. Attaching moves the tree to the mount point, detaching
//! moves it back, so "unmounted" really hides the files, as on macOS.

use super::{Backend, Store};
use crate::layout::Layout;
use anyhow::{Context, Result, bail};
use std::cell::Cell;
use std::path::{Path, PathBuf};

pub(super) static DIR: Dir = Dir;

thread_local! {
    static ON: Cell<bool> = const { Cell::new(false) };
}

/// Makes `Backend::detect` pick this store on the calling thread, so `init`
/// in a test records it. Per thread: tests run in parallel.
pub(crate) fn use_on_this_thread() {
    ON.with(|on| on.set(true));
}

pub(super) fn chosen() -> bool {
    ON.with(Cell::get)
}

/// In a tree's root, outside the worktree (`<mount>/<repo>`): tells an
/// attached tree from an empty or leftover mount point. The golden tree's
/// holds its generation, so a reset knows where to put it back.
const MARK: &str = ".clove-dir-store";

pub(super) struct Dir;

/// Apparent bytes of the files under `p`.
fn du(p: &Path) -> u64 {
    match p.symlink_metadata() {
        Ok(m) if m.is_dir() => std::fs::read_dir(p)
            .map(|rd| rd.flatten().map(|e| du(&e.path())).sum())
            .unwrap_or(0),
        Ok(m) if m.is_file() => m.len(),
        _ => 0,
    }
}

fn tree(dir: PathBuf) -> PathBuf {
    dir.join(Backend::Dir.file_name())
}

fn attached(mount: &Path) -> bool {
    mount.join(MARK).is_file()
}

fn attach(storage: &Path, mount: &Path) -> Result<()> {
    if attached(mount) {
        return Ok(());
    }
    if !storage.is_dir() {
        bail!("{} is missing", storage.display());
    }
    if mount.is_dir() {
        std::fs::remove_dir(mount).with_context(|| format!("{} is not empty", mount.display()))?;
    }
    if let Some(p) = mount.parent() {
        std::fs::create_dir_all(p)?;
    }
    std::fs::rename(storage, mount).with_context(|| format!("attach {}", mount.display()))
}

fn detach(mount: &Path, storage: &Path) -> Result<()> {
    if !attached(mount) {
        return Ok(());
    }
    std::fs::rename(mount, storage).with_context(|| format!("detach {}", mount.display()))
}

/// A copy of `src` at `dst` (replaced), symlinks kept as links.
fn copy(src: &Path, dst: &Path) -> Result<()> {
    if dst.exists() {
        std::fs::remove_dir_all(dst)?;
    }
    if let Some(p) = dst.parent() {
        std::fs::create_dir_all(p)?;
    }
    copy_into(src, dst).with_context(|| format!("copy {} to {}", src.display(), dst.display()))
}

fn copy_into(src: &Path, dst: &Path) -> std::io::Result<()> {
    std::fs::create_dir(dst)?;
    for e in std::fs::read_dir(src)? {
        let e = e?;
        let (from, to) = (e.path(), dst.join(e.file_name()));
        let kind = e.file_type()?;
        if kind.is_symlink() {
            std::os::unix::fs::symlink(std::fs::read_link(&from)?, &to)?;
        } else if kind.is_dir() {
            copy_into(&from, &to)?;
        } else {
            std::fs::copy(&from, &to)?;
        }
    }
    Ok(())
}

impl Dir {
    fn clone_tree(l: &Layout, name: &str) -> PathBuf {
        tree(l.clone_dir(name))
    }

    fn aside(l: &Layout, name: &str) -> PathBuf {
        l.clone_dir(name).join("tree.rewinding")
    }

    /// The clone's files wherever they are now: at its mount or put away.
    fn live(l: &Layout, name: &str, mount: &Path) -> PathBuf {
        if attached(mount) {
            mount.to_path_buf()
        } else {
            Self::clone_tree(l, name)
        }
    }

    /// Puts the golden tree back in the generation it came from, which
    /// `golden_attach` wrote in its mark.
    fn golden_detach(l: &Layout) -> Result<()> {
        let mount = l.golden_mount();
        if !attached(&mount) {
            return Ok(());
        }
        let g: u32 = std::fs::read_to_string(mount.join(MARK))?
            .trim()
            .parse()
            .context("golden mark")?;
        detach(&mount, &tree(l.golden_gen_dir(g)))
    }
}

impl Store for Dir {
    fn golden_mount(&self, l: &Layout) -> PathBuf {
        l.golden_mount()
    }

    fn golden_reset(&self, l: &Layout) -> Result<()> {
        Self::golden_detach(l)
    }

    fn golden_create(&self, l: &Layout, g: u32) -> Result<()> {
        let t = tree(l.golden_gen_dir(g));
        std::fs::create_dir_all(&t)?;
        std::fs::write(t.join(MARK), "")?;
        Ok(())
    }

    fn golden_derive(&self, l: &Layout, from: u32, to: u32) -> Result<()> {
        copy(&tree(l.golden_gen_dir(from)), &tree(l.golden_gen_dir(to)))
    }

    fn golden_attach(&self, l: &Layout, g: u32) -> Result<()> {
        let t = tree(l.golden_gen_dir(g));
        if !attached(&l.golden_mount()) {
            std::fs::write(t.join(MARK), g.to_string())?;
        }
        attach(&t, &l.golden_mount())
    }

    fn golden_seal(&self, l: &Layout, _g: u32) -> Result<()> {
        Self::golden_detach(l)
    }

    fn golden_abort(&self, l: &Layout) {
        let _ = Self::golden_detach(l);
    }

    fn golden_stuck(&self, l: &Layout) -> bool {
        attached(&l.golden_mount())
    }

    fn golden_drop(&self, _l: &Layout, _g: u32) -> Result<()> {
        Ok(())
    }

    fn golden_bytes(&self, _l: &Layout, _g: u32) -> u64 {
        0
    }

    fn clone_create(&self, l: &Layout, g: u32, name: &str, _mount: &Path) -> Result<()> {
        copy(&tree(l.golden_gen_dir(g)), &Self::clone_tree(l, name))
    }

    fn clone_attach(&self, l: &Layout, name: &str, mount: &Path) -> Result<()> {
        attach(&Self::clone_tree(l, name), mount)
    }

    fn clone_detach(&self, l: &Layout, name: &str, mount: &Path, _force: bool) -> Result<()> {
        detach(mount, &Self::clone_tree(l, name))
    }

    fn clone_delete(&self, _l: &Layout, _name: &str, _mount: &Path) -> Result<()> {
        Ok(())
    }

    fn clone_attached(&self, _l: &Layout, _name: &str, mount: &Path) -> bool {
        attached(mount)
    }

    fn clone_bytes(&self, _l: &Layout, _name: &str, _mount: &Path) -> (u64, u64) {
        (0, 0)
    }

    fn trash_bytes(&self, l: &Layout, id: &str) -> u64 {
        du(&l.trash_entry(id))
    }

    fn checkpoint_create(&self, l: &Layout, name: &str, mount: &Path, id: &str) -> Result<()> {
        copy(&Self::live(l, name, mount), &tree(l.checkpoint_dir(name, id)))
    }

    // As macOS does it: the live tree goes aside until the copy is in place.
    fn checkpoint_restore(&self, l: &Layout, name: &str, mount: &Path, id: &str, _force: bool) -> Result<()> {
        let saved = tree(l.checkpoint_dir(name, id));
        if !saved.is_dir() {
            bail!("checkpoint {id} has no tree at {}", saved.display());
        }
        let (live, aside) = (Self::clone_tree(l, name), Self::aside(l, name));
        detach(mount, &live)?;
        std::fs::rename(&live, &aside)?;
        copy(&saved, &live)?;
        std::fs::remove_dir_all(&aside)?;
        attach(&live, mount)
    }

    fn rewind_interrupted(&self, l: &Layout, name: &str, mount: &Path) -> bool {
        !attached(mount) && !Self::clone_tree(l, name).exists() && Self::aside(l, name).is_dir()
    }

    fn rewind_undo(&self, l: &Layout, name: &str, _mount: &Path) -> Result<()> {
        Ok(std::fs::rename(Self::aside(l, name), Self::clone_tree(l, name))?)
    }

    fn checkpoint_rename(&self, _l: &Layout, _name: &str, _from: &str, _to: &str) -> Result<()> {
        Ok(())
    }

    fn checkpoint_delete(&self, _l: &Layout, _name: &str, _id: &str) -> Result<()> {
        Ok(())
    }

    fn checkpoint_bytes(&self, _l: &Layout, _name: &str, _id: &str) -> u64 {
        0
    }

    fn clone_fork(
        &self,
        l: &Layout,
        from: &str,
        from_mount: &Path,
        to: &str,
        _to_mount: &Path,
    ) -> Result<()> {
        copy(&Self::live(l, from, from_mount), &Self::clone_tree(l, to))
    }

    fn unmount_volume(&self, _l: &Layout, _force: bool) -> Result<bool> {
        Ok(false)
    }

    fn deinit(&self, _l: &Layout) -> Result<()> {
        Ok(())
    }
}
