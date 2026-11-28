use anyhow::{Context, Result, bail};
#[cfg(target_os = "macos")]
use std::ffi::CString;
#[cfg(target_os = "macos")]
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// Copy-on-write clone of a single file (or directory) with `clonefile(2)`.
/// O(1) for a file, which is the whole point: an image clone costs one syscall.
#[cfg(target_os = "macos")]
pub(crate) fn clonefile(src: &Path, dst: &Path) -> Result<()> {
    let s = CString::new(src.as_os_str().as_bytes())?;
    let d = CString::new(dst.as_os_str().as_bytes())?;
    // SAFETY: both pointers are valid NUL-terminated strings for the call.
    let rc = unsafe { libc::clonefile(s.as_ptr(), d.as_ptr(), 0) };
    if rc != 0 {
        let err = std::io::Error::last_os_error();
        bail!(
            "clonefile {} -> {}: {err} (both paths must be on the same APFS volume)",
            src.display(),
            dst.display()
        );
    }
    Ok(())
}

/// AppImage runtime environment variables that must not leak into external
/// child processes (or a newly relaunched AppImage). `APPIMAGE_EXTRACT_AND_RUN`
/// is intentionally preserved for hosts without FUSE 2.
const APPIMAGE_SCRUB_ENVS: &[&str] = &[
    "APPIMAGE",
    "APPDIR",
    "OWD",
    "LD_LIBRARY_PATH",
    "LD_PRELOAD",
    "GIO_MODULE_DIR",
    "GDK_PIXBUF_MODULE_FILE",
    "GTK_PATH",
];

/// Strips AppImage runtime variables from `cmd` when this process is running
/// inside an AppImage. No-op otherwise.
pub fn scrub_appimage_env(cmd: &mut Command) -> &mut Command {
    if std::env::var_os("APPIMAGE").is_some() {
        for v in APPIMAGE_SCRUB_ENVS {
            cmd.env_remove(v);
        }
    }
    cmd
}

/// Runs a command and returns trimmed stdout, failing with stderr on non-zero exit.
pub(crate) fn run(cmd: &mut Command) -> Result<String> {
    let out = output(cmd)?;
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

pub fn output(cmd: &mut Command) -> Result<Output> {
    scrub_appimage_env(cmd);
    let desc = describe(cmd);
    let out = cmd.output().with_context(|| format!("running {desc}"))?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        let stdout = String::from_utf8_lossy(&out.stdout);
        let msg = if stderr.trim().is_empty() {
            stdout.trim().to_string()
        } else {
            stderr.trim().to_string()
        };
        bail!("{desc} failed ({}): {msg}", out.status);
    }
    Ok(out)
}

pub(crate) fn describe(cmd: &Command) -> String {
    let mut s = cmd.get_program().to_string_lossy().to_string();
    for a in cmd.get_args() {
        s.push(' ');
        s.push_str(&a.to_string_lossy());
    }
    s
}

pub fn which(bin: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|d| d.join(bin))
        .find(|p| p.is_file())
}

pub fn home() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/"))
}

/// Expands `~` and `{key}` placeholders.
pub(crate) fn expand(template: &str, vars: &[(&str, &str)]) -> PathBuf {
    let mut s = template.to_string();
    if let Some(rest) = s.strip_prefix("~/") {
        s = format!("{}/{rest}", home().display());
    }
    for (k, v) in vars {
        s = s.replace(&format!("{{{k}}}"), v);
    }
    PathBuf::from(s)
}

/// Allocated bytes on disk (what `du` reports), not the apparent size.
#[cfg(target_os = "macos")]
pub(crate) fn allocated_bytes(path: &Path) -> u64 {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata(path).map(|m| m.blocks() * 512).unwrap_or(0)
}

/// Bytes of `path` not shared with any clone: what deleting it would free.
/// Uses APFS's ATTR_CMNEXT_PRIVATESIZE; falls back to allocated size.
#[cfg(target_os = "macos")]
pub(crate) fn private_bytes(path: &Path) -> u64 {
    let Ok(c) = CString::new(path.as_os_str().as_bytes()) else {
        return 0;
    };
    // SAFETY: zeroed attrlist is valid; we set the fields getattrlist reads.
    let mut al: libc::attrlist = unsafe { std::mem::zeroed() };
    al.bitmapcount = libc::ATTR_BIT_MAP_COUNT;
    al.forkattr = libc::ATTR_CMNEXT_PRIVATESIZE;
    #[repr(C, packed(4))]
    struct Buf {
        len: u32,
        private: libc::off_t,
    }
    let mut buf = Buf { len: 0, private: 0 };
    // SAFETY: buf is large enough for the one attribute requested.
    let rc = unsafe {
        libc::getattrlist(
            c.as_ptr(),
            (&mut al as *mut libc::attrlist).cast(),
            (&mut buf as *mut Buf).cast(),
            std::mem::size_of::<Buf>(),
            libc::FSOPT_ATTR_CMN_EXTENDED,
        )
    };
    if rc != 0 {
        return allocated_bytes(path);
    }
    let private = buf.private;
    private.max(0) as u64
}

pub fn now_unix() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// An env var set to anything but empty or `0`.
pub(crate) fn env_flag(name: &str) -> bool {
    std::env::var_os(name).is_some_and(|v| !v.is_empty() && v != "0")
}

/// Replaces `path` so readers see the old or the new content, never a mix,
/// even with several clove processes writing it or after a crash. The parent
/// must exist. A new file gets mode 0o666 minus the umask; an existing one
/// keeps its permissions.
pub(crate) fn write_atomic(path: &Path, data: &[u8]) -> Result<()> {
    write_atomic_mode(path, data, 0o666)
}

/// [`write_atomic`], creating a new file with `mode` (minus the umask).
pub(crate) fn write_atomic_mode(path: &Path, data: &[u8], mode: u32) -> Result<()> {
    use std::io::{ErrorKind, Write};
    use std::os::unix::fs::OpenOptionsExt;
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let parent = match path.parent() {
        Some(p) if !p.as_os_str().is_empty() => p,
        _ => Path::new("."),
    };
    let (tmp, mut file) = loop {
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let tmp = parent.join(format!(".clove-{}-{n}.tmp", std::process::id()));
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(mode)
            .open(&tmp)
        {
            Ok(file) => break (tmp, file),
            Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e).with_context(|| format!("create {}", tmp.display())),
        }
    };
    let result = (|| -> std::io::Result<()> {
        file.write_all(data)?;
        match std::fs::metadata(path) {
            Ok(meta) => file.set_permissions(meta.permissions())?,
            Err(e) if e.kind() == ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
        file.sync_all()?;
        drop(file);
        std::fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result.with_context(|| format!("write {}", path.display()))
}

/// Advisory exclusive lock on a file, released on drop.
pub struct FileLock(std::fs::File);

impl FileLock {
    pub fn acquire(path: &Path) -> Result<Self> {
        use std::os::fd::AsRawFd;
        let f = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(path)
            .with_context(|| format!("open lock {}", path.display()))?;
        // SAFETY: fd is valid for the lifetime of `f`.
        let rc = unsafe { libc::flock(f.as_raw_fd(), libc::LOCK_EX) };
        if rc != 0 {
            bail!("lock {}: {}", path.display(), std::io::Error::last_os_error());
        }
        Ok(Self(f))
    }

    /// Fails immediately when another process holds the lock.
    pub fn try_acquire(path: &Path) -> Result<Self> {
        let f = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(path)?;
        Self::try_lock(f, path)
    }

    /// Like [`FileLock::try_acquire`], but fails when `path` is missing
    /// instead of creating it.
    pub fn try_acquire_existing(path: &Path) -> Result<Self> {
        let f = std::fs::OpenOptions::new().write(true).open(path)?;
        Self::try_lock(f, path)
    }

    fn try_lock(f: std::fs::File, path: &Path) -> Result<Self> {
        use std::os::fd::AsRawFd;
        // SAFETY: fd is valid for the lifetime of `f`.
        let rc = unsafe { libc::flock(f.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
        if rc != 0 {
            bail!("{} is held by another clove process", path.display());
        }
        Ok(Self(f))
    }
}

impl Drop for FileLock {
    fn drop(&mut self) {
        use std::os::fd::AsRawFd;
        // SAFETY: fd is still open.
        unsafe { libc::flock(self.0.as_raw_fd(), libc::LOCK_UN) };
    }
}

pub fn human_bytes(b: u64) -> String {
    const UNITS: [&str; 5] = ["B", "K", "M", "G", "T"];
    let mut v = b as f64;
    let mut i = 0;
    while v >= 1024.0 && i < UNITS.len() - 1 {
        v /= 1024.0;
        i += 1;
    }
    if i == 0 {
        format!("{b}B")
    } else if v < 10.0 {
        format!("{v:.1}{}", UNITS[i])
    } else {
        format!("{v:.0}{}", UNITS[i])
    }
}

/// `500ms`, `1.2s`, `2m05s`.
pub fn human_ms(ms: f64) -> String {
    if ms < 1000.0 {
        format!("{}ms", ms.round() as u64)
    } else if ms < 60_000.0 {
        format!("{:.1}s", ms / 1000.0)
    } else {
        format!(
            "{}m{:02}s",
            (ms / 60_000.0) as u64,
            ((ms % 60_000.0) / 1000.0) as u64
        )
    }
}

/// Shortens `$HOME/...` to `~/...`. An empty or `/` home (a service's
/// environment) would match every path.
pub fn tilde(p: &Path) -> String {
    let home = home();
    match p.strip_prefix(&home) {
        Ok(rest) if !home.as_os_str().is_empty() && home != Path::new("/") => {
            format!("~/{}", rest.display())
        }
        _ => p.display().to_string(),
    }
}

pub fn human_age(secs: u64) -> String {
    match secs {
        0..=59 => format!("{secs}s"),
        60..=3599 => format!("{}m", secs / 60),
        3600..=86_399 => format!("{}h", secs / 3600),
        _ => format!("{}d", secs / 86_400),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn durations() {
        assert_eq!(human_ms(8.2), "8ms");
        assert_eq!(human_ms(500.0), "500ms");
        assert_eq!(human_ms(999.4), "999ms");
        assert_eq!(human_ms(1240.0), "1.2s");
        assert_eq!(human_ms(125_000.0), "2m05s");
    }

    #[test]
    fn tilde_shortens_only_under_home() {
        let h = home();
        if h.as_os_str().is_empty() || h == Path::new("/") {
            return;
        }
        assert_eq!(tilde(&h.join("src/mono")), "~/src/mono");
        assert_eq!(tilde(Path::new("/opt/x")), "/opt/x");
    }

    #[test]
    fn expands_templates() {
        let p = expand(
            "{repo_parent}/{repo}.clove",
            &[("repo", "mono"), ("repo_parent", "/src")],
        );
        assert_eq!(p, PathBuf::from("/src/mono.clove"));
    }

    #[test]
    fn concurrent_atomic_writes_never_mix() {
        use std::os::unix::fs::PermissionsExt;
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("meta.json");
        write_atomic(&path, b"first").unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
        let bodies: Vec<Vec<u8>> = (0..8u8).map(|i| vec![b'a' + i; 64 << 10]).collect();
        std::thread::scope(|s| {
            for b in &bodies {
                let path = &path;
                s.spawn(move || {
                    for _ in 0..20 {
                        write_atomic(path, b).unwrap();
                    }
                });
            }
        });
        let got = std::fs::read(&path).unwrap();
        assert!(bodies.contains(&got), "a torn write");
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        let left: Vec<_> = std::fs::read_dir(d.path())
            .unwrap()
            .flatten()
            .map(|e| e.file_name())
            .collect();
        assert_eq!(left, ["meta.json"]);
    }

    #[test]
    fn human_units() {
        assert_eq!(human_bytes(512), "512B");
        assert_eq!(human_bytes(3 * 1024 * 1024 * 1024 / 2), "1.5G");
        assert_eq!(human_age(7200), "2h");
    }
}

#[cfg(all(test, target_os = "macos"))]
mod private_size_tests {
    #[test]
    fn clone_shares_blocks() {
        let d = tempfile::tempdir().unwrap();
        let a = d.path().join("a");
        std::fs::write(&a, vec![7u8; 4 << 20]).unwrap();
        let b = d.path().join("b");
        super::clonefile(&a, &b).unwrap();
        assert!(
            super::private_bytes(&b) < 1 << 20,
            "fresh clone shares its blocks"
        );
        {
            use std::io::Write;
            let mut f = std::fs::File::create(&b).unwrap();
            f.write_all(&vec![9u8; 4 << 20]).unwrap();
            // APFS allocates on flush; measuring before it can read low.
            f.sync_all().unwrap();
        }
        assert!(super::private_bytes(&b) >= 4 << 20);
    }
}
