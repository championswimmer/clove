//! Linux mount queries (/proc/self/mountinfo, statfs) and volume users via /proc.

use super::VolumeUser;
use std::path::{Path, PathBuf};

fn statfs(path: &Path) -> Option<libc::statfs> {
    use std::os::unix::ffi::OsStrExt;
    let c = std::ffi::CString::new(path.as_os_str().as_bytes()).ok()?;
    // SAFETY: zeroed statfs is a valid out-parameter; c is NUL-terminated.
    let mut st: libc::statfs = unsafe { std::mem::zeroed() };
    let rc = unsafe { libc::statfs(c.as_ptr(), &mut st) };
    (rc == 0).then_some(st)
}

pub(crate) const BTRFS_MAGIC: u64 = 0x9123_683E;

/// statfs f_type of the filesystem holding `path`.
pub(crate) fn fs_magic(path: &Path) -> Option<u64> {
    #[allow(clippy::unnecessary_cast)]
    statfs(path).map(|st| st.f_type as u64)
}

/// Bytes in use on the filesystem holding `path`.
pub(crate) fn fs_used_bytes(path: &Path) -> Option<u64> {
    #[allow(clippy::unnecessary_cast)]
    statfs(path).map(|st| (st.f_blocks as u64).saturating_sub(st.f_bfree as u64) * st.f_bsize as u64)
}

struct Mount {
    point: PathBuf,
    /// The directory of the filesystem shown at `point`: "/" for the whole of
    /// it, a subdirectory for a bind mount.
    root: String,
    source: String,
}

/// /proc/self/mountinfo lines, octal escapes undone.
fn parse_mounts(s: &str) -> Vec<Mount> {
    s.lines()
        .filter_map(|l| {
            let mut fields = l.split(' ');
            let root = fields.nth(3)?;
            let point = fields.next()?;
            // After the " - " separator: fstype, source, super options.
            let source = l.split_once(" - ")?.1.split(' ').nth(1)?;
            Some(Mount {
                point: PathBuf::from(unescape(point)),
                root: unescape(root),
                source: unescape(source),
            })
        })
        .collect()
}

fn mounts() -> Vec<Mount> {
    std::fs::read_to_string("/proc/self/mountinfo")
        .map(|s| parse_mounts(&s))
        .unwrap_or_default()
}

/// Where `dev` (e.g. /dev/loop3) is mounted whole, if anywhere. Bind mounts of
/// a folder inside it don't count: Docker Desktop on WSL keeps one for every
/// clone a container used, after the container is gone.
pub(crate) fn mount_point_of(dev: &str) -> Option<PathBuf> {
    mount_point_in(&mounts(), dev)
}

fn mount_point_in(mounts: &[Mount], dev: &str) -> Option<PathBuf> {
    mounts
        .iter()
        .find(|m| m.source == dev && m.root == "/")
        .map(|m| m.point.clone())
}

/// Device mounted at `path` (e.g. /dev/loop3).
pub(crate) fn mount_source(path: &Path) -> Option<String> {
    let want = path.canonicalize().ok()?;
    mounts()
        .into_iter()
        .rev()
        .find(|m| m.point == want)
        .map(|m| m.source)
}

pub(crate) fn unescape(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'\\'
            && i + 3 < b.len()
            && let Ok(v) = u8::from_str_radix(&s[i + 1..i + 4], 8)
        {
            out.push(v);
            i += 4;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// True when a filesystem is mounted exactly at `path`. statfs can't say on
/// Linux, and st_dev changes at every btrfs subvolume, so read mountinfo.
pub fn is_mounted(path: &Path) -> bool {
    let Ok(want) = path.canonicalize() else {
        return false;
    };
    mounts().iter().any(|m| m.point == want)
}

/// Processes with their cwd, root or an open file under `dir`.
pub fn users(dir: &Path) -> Vec<VolumeUser> {
    users_of(&[dir.to_path_buf()]).pop().unwrap_or_default()
}

/// [`users`] of several folders, in their order, with each user's listening
/// TCP ports. One walk of /proc for all of them.
pub fn users_of(dirs: &[PathBuf]) -> Vec<Vec<VolumeUser>> {
    let mut out = vec![vec![]; dirs.len()];
    let want: Vec<Option<PathBuf>> = dirs.iter().map(|d| d.canonicalize().ok()).collect();
    if want.iter().all(Option::is_none) {
        return out;
    }
    let me = std::process::id() as i32;
    let Ok(procs) = std::fs::read_dir("/proc") else {
        return out;
    };
    let mut listening: Option<std::collections::HashMap<u64, u16>> = None;
    for p in procs.flatten() {
        let Some(pid) = p.file_name().to_str().and_then(|s| s.parse::<i32>().ok()) else {
            continue;
        };
        if pid == me {
            continue;
        }
        let base = p.path();
        let mut links: Vec<PathBuf> = ["cwd", "root"]
            .iter()
            .filter_map(|l| std::fs::read_link(base.join(l)).ok())
            .collect();
        let mut sockets = vec![];
        if let Ok(fds) = std::fs::read_dir(base.join("fd")) {
            for t in fds.flatten().filter_map(|f| std::fs::read_link(f.path()).ok()) {
                match t.to_str().and_then(|s| s.strip_prefix("socket:[")) {
                    Some(inode) => sockets.extend(inode.trim_end_matches(']').parse::<u64>().ok()),
                    None => links.push(t),
                }
            }
        }
        let hits: Vec<usize> = want
            .iter()
            .enumerate()
            .filter(|(_, w)| w.as_ref().is_some_and(|w| links.iter().any(|l| l.starts_with(w))))
            .map(|(i, _)| i)
            .collect();
        if hits.is_empty() {
            continue;
        }
        let command = std::fs::read_to_string(base.join("comm"))
            .map(|s| s.trim().to_string())
            .unwrap_or_default();
        let ports = if sockets.is_empty() {
            vec![]
        } else {
            let l = listening.get_or_insert_with(listening_ports);
            let mut v: Vec<u16> = sockets.iter().filter_map(|i| l.get(i).copied()).collect();
            v.sort_unstable();
            v.dedup();
            v
        };
        for i in hits {
            out[i].push(VolumeUser {
                pid,
                command: command.clone(),
                ports: ports.clone(),
            });
        }
    }
    out
}

/// Socket inode → port of every listening TCP socket.
fn listening_ports() -> std::collections::HashMap<u64, u16> {
    let mut m = std::collections::HashMap::new();
    for f in ["/proc/net/tcp", "/proc/net/tcp6"] {
        if let Ok(s) = std::fs::read_to_string(f) {
            m.extend(s.lines().skip(1).filter_map(parse_tcp_line));
        }
    }
    m
}

/// `  0: 00000000:0BB8 00000000:0000 0A ... inode`: (inode, port) when LISTEN (0A).
fn parse_tcp_line(l: &str) -> Option<(u64, u16)> {
    let f: Vec<&str> = l.split_whitespace().collect();
    if f.get(3)? != &"0A" {
        return None;
    }
    let port = u16::from_str_radix(f.get(1)?.rsplit(':').next()?, 16).ok()?;
    Some((f.get(9)?.parse().ok()?, port))
}

/// A process from /proc: parent, owner, start time, executable, arguments.
pub(crate) fn proc_cwd(pid: i32) -> Option<PathBuf> {
    std::fs::read_link(format!("/proc/{pid}/cwd")).ok()
}

pub(crate) fn proc_info(pid: i32) -> Option<super::ProcInfo> {
    use std::os::unix::fs::MetadataExt;
    let base = PathBuf::from(format!("/proc/{pid}"));
    let stat = std::fs::read_to_string(base.join("stat")).ok()?;
    // pid (comm) state ppid ... starttime is field 22; comm may hold spaces.
    let (head, tail) = stat.rsplit_once(')')?;
    let comm = head.split_once('(')?.1.to_string();
    let rest: Vec<&str> = tail.split_whitespace().collect();
    let ppid = rest.get(1)?.parse().ok()?;
    let started = rest
        .get(19)
        .and_then(|t| t.parse::<u64>().ok())
        .and_then(|ticks| {
            // SAFETY: sysconf has no preconditions.
            let hz = unsafe { libc::sysconf(libc::_SC_CLK_TCK) };
            (hz > 0).then(|| boot_time().map(|b| b + ticks / hz as u64))?
        });
    let args = std::fs::read(base.join("cmdline")).ok().and_then(|b| {
        let v: Vec<String> = b
            .split(|&c| c == 0)
            .filter(|a| !a.is_empty())
            .map(|a| String::from_utf8_lossy(a).into_owned())
            .collect();
        (!v.is_empty()).then_some(v)
    });
    Some(super::ProcInfo {
        ppid,
        uid: std::fs::metadata(&base).ok()?.uid(),
        comm,
        exe: std::fs::read_link(base.join("exe")).ok(),
        started,
        args,
    })
}

/// Boot time in unix seconds (`btime` in /proc/stat).
fn boot_time() -> Option<u64> {
    std::fs::read_to_string("/proc/stat")
        .ok()?
        .lines()
        .find_map(|l| l.strip_prefix("btime ")?.trim().parse().ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unescapes_mountinfo() {
        assert_eq!(unescape(r"/a\040b"), "/a b");
        assert_eq!(unescape("/plain"), "/plain");
    }

    #[test]
    fn finds_the_whole_mount_not_a_bind_mount_of_a_clone() {
        let mounts = parse_mounts(
            "2050 786 0:184 /feat-a/demo /mnt/wsl/docker-desktop-bind-mounts/Ubuntu/f633 rw,relatime shared:573 - btrfs /dev/loop3 rw\n\
             2051 786 0:184 / /mnt/wsl/clove/my\\040repo rw,relatime shared:574 - btrfs /dev/loop3 rw\n",
        );
        assert_eq!(
            mount_point_in(&mounts, "/dev/loop3"),
            Some(PathBuf::from("/mnt/wsl/clove/my repo"))
        );
        assert_eq!(mount_point_in(&mounts[..1], "/dev/loop3"), None);
        assert_eq!(mount_point_in(&mounts, "/dev/loop4"), None);
    }

    #[test]
    fn root_is_mounted_and_tmp_dir_is_not() {
        assert!(is_mounted(Path::new("/")));
        let d = tempfile::tempdir().unwrap();
        assert!(!is_mounted(d.path()));
    }

    #[test]
    fn finds_a_child_by_cwd() {
        let d = tempfile::tempdir().unwrap();
        let mut child = std::process::Command::new("sleep")
            .arg("5")
            .current_dir(d.path())
            .spawn()
            .unwrap();
        let found = users(d.path()).iter().any(|u| u.pid == child.id() as i32);
        let _ = child.kill();
        let _ = child.wait();
        assert!(found);
    }

    #[test]
    fn parses_listening_tcp_lines() {
        let l = "   0: 00000000:0BB8 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 41234 1";
        assert_eq!(parse_tcp_line(l), Some((41234, 3000)));
        let est =
            "   1: 0100007F:1F90 0100007F:D2F0 01 00000000:00000000 00:00000000 00000000  1000        0 5 1";
        assert_eq!(parse_tcp_line(est), None);
    }

    #[test]
    fn reads_our_own_process() {
        let info = proc_info(std::process::id() as i32).unwrap();
        assert_eq!(info.uid, unsafe { libc::getuid() });
        assert!(info.started.is_some() && info.args.is_some());
    }
}
