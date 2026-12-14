//! The processes using a clone: what they are, which app they run under,
//! the ports they listen on; and stopping them.
//!
//! One scan answers for every clone of a repo: an `lsof` on macOS (its cost
//! is walking every process, ~130ms, whatever the number of mounts), a walk
//! of /proc on Linux. The rest is syscalls: no `ps`.

use crate::backend::{self, ProcInfo, VolumeUser};
use crate::repo::Clove;
use anyhow::{Result, bail};
use serde::Serialize;
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::time::Duration;

#[derive(Debug, Clone, Serialize, PartialEq, Eq, Default)]
pub struct CloneProcess {
    pub pid: i32,
    pub ppid: i32,
    /// Program name: `zsh`, `node`, `claude`.
    pub command: String,
    /// What it is, in words: `git fsmonitor`, `turbo daemon (node)`, else `command`.
    pub label: String,
    /// Command line, the program by name and home as `~`; empty when the
    /// kernel won't say (another user's process).
    pub args: String,
    /// The app it runs under, found up its parents: `Ghostty`, `Visual
    /// Studio Code`, `Rex`. None: none (a daemon, or a detached session).
    pub app: Option<String>,
    /// A tool between it and the app: `claude`, `tmux`, `ssh`.
    pub via: Option<String>,
    /// TCP ports it listens on.
    pub ports: Vec<u16>,
    /// Seconds since it started, when known.
    pub age_secs: Option<u64>,
    /// Why clove won't stop it (clove itself, another user's); None: it may.
    pub keep: Option<String>,
    /// A helper clove stops by itself before it unmounts, removes or renames
    /// the clone (git's fsmonitor, a daemon started from it): not "in use".
    #[serde(default)]
    pub helper: bool,
}

/// A process that keeps a clone busy, as a person needs it to find and close it.
#[derive(Debug, Clone, Serialize, PartialEq, Eq, Default)]
pub struct Holder {
    pub pid: i32,
    /// Program name: `zsh`, `node`.
    pub command: String,
    /// The app it runs under, found up its parents: `Ghostty`, `Code`.
    pub app: Option<String>,
    /// Its working directory, relative to the clone's checkout; empty at its
    /// root, None outside the clone or when the kernel won't say.
    pub cwd: Option<String>,
    /// A shell with nothing running in it: closing it loses nothing.
    pub idle_shell: bool,
}

impl Holder {
    /// "a Ghostty terminal is open in it (zsh, pid 12, in packages/api)".
    pub fn sentence(&self) -> String {
        let mut detail = vec![];
        let shell = is_shell(&self.command);
        if shell || self.app.is_some() {
            detail.push(self.command.clone());
        }
        detail.push(format!("pid {}", self.pid));
        if let Some(d) = self.cwd.as_deref().filter(|d| !d.is_empty()) {
            detail.push(format!("in {d}"));
        }
        let detail = detail.join(", ");
        match (&self.app, shell) {
            (Some(app), true) if self.idle_shell => format!("a {app} terminal is open in it ({detail})"),
            (Some(app), true) => format!("a {app} terminal is running something in it ({detail})"),
            (None, true) => format!("a shell is open in it ({detail})"),
            (Some(app), false) => format!("{app} is using it ({detail})"),
            (None, false) => format!("{} is using it ({detail})", self.command),
        }
    }

    /// "Ghostty · zsh 12": the app, then the process.
    pub fn short(&self) -> String {
        let p = format!("{} {}", self.command, self.pid);
        match &self.app {
            Some(app) => format!("{app} · {p}"),
            None => p,
        }
    }
}

/// Why a clone is busy, in words: the one holder, or the first and a count.
pub fn busy_reason(holders: &[Holder]) -> String {
    match holders {
        [] => "a shell, editor or dev server is using it".into(),
        [h] => h.sentence(),
        [h, rest @ ..] => format!(
            "{}, and {} other process{} use{} it",
            h.sentence(),
            rest.len(),
            if rest.len() == 1 { "" } else { "es" },
            if rest.len() == 1 { "s" } else { "" },
        ),
    }
}

/// Who of `users` holds the volume mounted at `mount`, described. Helpers
/// clove stops by itself are left out; terminals come first.
pub(crate) fn holders(mount: &Path, users: &[VolumeUser]) -> Vec<Holder> {
    if users.is_empty() {
        return vec![];
    }
    let parents: std::collections::HashSet<i32> =
        backend::processes().into_iter().map(|(_, pp, _)| pp).collect();
    let mut tree = Tree::default();
    let mut out: Vec<Holder> = users
        .iter()
        .filter_map(|u| tree.holder(u, mount, backend::proc_cwd(u.pid), !parents.contains(&u.pid)))
        .collect();
    out.sort_by_key(|h| (h.app.is_none(), !is_shell(&h.command), h.pid));
    out
}

/// `cwd` relative to the clone's checkout: the volume holds the checkout
/// one folder down (see [`Clove::clone_worktree`]), named by `is_checkout`.
fn clone_relative(mount: &Path, cwd: &Path, is_checkout: impl Fn(&Path) -> bool) -> Option<String> {
    let real = mount.canonicalize().ok();
    let rel = cwd
        .strip_prefix(mount)
        .ok()
        .or_else(|| real.as_deref().and_then(|m| cwd.strip_prefix(m).ok()))?;
    let rel = match rel.components().next() {
        Some(first) if is_checkout(&mount.join(first)) => rel.strip_prefix(first).unwrap_or(rel),
        _ => rel,
    };
    Some(rel.to_string_lossy().into_owned())
}

/// What [`Clove::stop_processes`] did.
#[derive(Debug, Clone, Serialize, PartialEq, Eq, Default)]
pub struct Stopped {
    /// Exited.
    pub stopped: Vec<i32>,
    /// Still running after the grace period (only without `kill`).
    pub running: Vec<i32>,
    /// Not signalled, and why.
    pub refused: Vec<Refused>,
    /// Clones that were waiting for these to exit, removed now.
    pub removed: Vec<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Refused {
    pub pid: i32,
    pub reason: String,
}

/// How long stopped processes get to exit before `kill` sends SIGKILL.
pub const GRACE: Duration = Duration::from_secs(3);

impl Clove {
    /// The processes using each of `names` (every clone when empty), by
    /// clone; an unmounted clone has none. One scan for all of them.
    pub fn processes(&self, names: &[String]) -> Result<BTreeMap<String, Vec<CloneProcess>>> {
        let names = if names.is_empty() {
            self.clone_names()?
        } else {
            names.to_vec()
        };
        let store = self.store()?;
        let mut mounts: Vec<(String, PathBuf)> = vec![];
        let mut out = BTreeMap::new();
        for n in names {
            let Some(meta) = self.clone_meta(&n)? else {
                bail!("no clone named `{n}`");
            };
            if store.clone_attached(&self.layout(), &n, &meta.mount) {
                mounts.push((n.clone(), meta.mount));
            }
            out.insert(n, vec![]);
        }
        let paths: Vec<PathBuf> = mounts.iter().map(|(_, m)| m.clone()).collect();
        let found = if paths.is_empty() {
            vec![]
        } else {
            backend::users_of(&paths)
        };
        let mut tree = Tree::default();
        let now = crate::util::now_unix();
        for ((name, mount), users) in mounts.iter().zip(found) {
            let mut list: Vec<CloneProcess> = users.iter().map(|u| tree.describe(u, now, mount)).collect();
            list.sort_by_key(|p| (std::cmp::Reverse(p.age_secs), p.pid));
            out.insert(name.clone(), list);
        }
        Ok(out)
    }

    /// Stops processes using clone `name`: `pids`, or every one clove may
    /// stop when None. Each is checked to still use the clone first; one
    /// that doesn't, or that clove won't stop (itself, its UIs, the shell
    /// that runs it, another user's), is refused. Shells get SIGHUP (an
    /// interactive one ignores SIGTERM), others SIGTERM; after [`GRACE`],
    /// `kill` sends SIGKILL to what still runs. A clone waiting to be
    /// removed once free goes right away when nothing uses it any more.
    pub fn stop_processes(&self, name: &str, pids: Option<&[i32]>, kill: bool) -> Result<Stopped> {
        let now = self
            .processes(&[name.to_string()])?
            .remove(name)
            .unwrap_or_default();
        let mut res = Stopped::default();
        let mut targets: Vec<&CloneProcess> = vec![];
        match pids {
            Some(pids) => {
                for &pid in pids {
                    match now.iter().find(|p| p.pid == pid) {
                        None => res.refused.push(Refused {
                            pid,
                            reason: format!("not using {name}"),
                        }),
                        Some(p) => match &p.keep {
                            Some(why) => res.refused.push(Refused {
                                pid,
                                reason: why.clone(),
                            }),
                            None => targets.push(p),
                        },
                    }
                }
            }
            None => {
                for p in &now {
                    match &p.keep {
                        Some(why) => res.refused.push(Refused {
                            pid: p.pid,
                            reason: why.clone(),
                        }),
                        None => targets.push(p),
                    }
                }
            }
        }
        // The last guard, the same one every other stop goes through.
        targets.retain(|p| backend::may_stop(p.pid));
        for p in &targets {
            let sig = if is_shell(&p.command) {
                libc::SIGHUP
            } else {
                libc::SIGTERM
            };
            // SAFETY: kill(2) on a pid just seen using the clone.
            unsafe { libc::kill(p.pid, sig) };
        }
        let pids: Vec<i32> = targets.iter().map(|p| p.pid).collect();
        let mut alive = wait_exit(&pids, GRACE);
        if kill && !alive.is_empty() {
            for &pid in &alive {
                // SAFETY: as above.
                unsafe { libc::kill(pid, libc::SIGKILL) };
            }
            alive = wait_exit(&alive, Duration::from_secs(1));
        }
        res.stopped = pids.iter().copied().filter(|p| !alive.contains(p)).collect();
        res.running = alive;
        if !res.stopped.is_empty() && self.pending_removals().iter().any(|n| n == name) {
            res.removed = self.remove_pending(&crate::Silent).0;
        }
        Ok(res)
    }
}

/// Pids of `pids` still alive after waiting up to `grace` for them to exit.
fn wait_exit(pids: &[i32], grace: Duration) -> Vec<i32> {
    let alive = |pid: &&i32| {
        // SAFETY: signal 0 only checks existence.
        unsafe { libc::kill(**pid, 0) == 0 }
    };
    let deadline = std::time::Instant::now() + grace;
    loop {
        let left: Vec<i32> = pids.iter().filter(alive).copied().collect();
        if left.is_empty() || std::time::Instant::now() >= deadline {
            return left;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn is_shell(command: &str) -> bool {
    matches!(
        command,
        "zsh" | "bash" | "sh" | "fish" | "dash" | "ksh" | "tcsh" | "csh" | "nu" | "xonsh" | "elvish"
    )
}

/// Process info, read once per pid for a whole scan (parents are shared).
#[derive(Default)]
struct Tree {
    seen: HashMap<i32, Option<ProcInfo>>,
    /// clove itself and the processes it runs under (the shell, a terminal).
    mine: Option<Vec<i32>>,
}

impl Tree {
    fn info(&mut self, pid: i32) -> Option<&ProcInfo> {
        self.seen
            .entry(pid)
            .or_insert_with(|| backend::proc_info(pid))
            .as_ref()
    }

    /// clove's own pid and its parents'.
    fn mine(&mut self) -> Vec<i32> {
        if let Some(m) = &self.mine {
            return m.clone();
        }
        let mut v = vec![std::process::id() as i32];
        let mut cur = v[0];
        while v.len() < 64 {
            match self.info(cur).map(|i| i.ppid) {
                Some(pp) if pp > 1 => {
                    v.push(pp);
                    cur = pp;
                }
                _ => break,
            }
        }
        self.mine = Some(v.clone());
        v
    }

    fn describe(&mut self, u: &VolumeUser, now: u64, mount: &Path) -> CloneProcess {
        let mine = self.mine();
        let info = self.info(u.pid).cloned();
        let command = info.as_ref().map_or_else(|| u.command.clone(), program);
        let args = info
            .as_ref()
            .and_then(|i| i.args.as_ref())
            .map(|a| short_args(a))
            .unwrap_or_default();
        let (app, via) = self.owner(u.pid);
        // SAFETY: getuid has no preconditions.
        let me = unsafe { libc::getuid() };
        let keep = if mine.first() == Some(&u.pid) || matches!(command.as_str(), "clove" | "clove-desktop") {
            Some("clove itself".to_string())
        } else if mine.contains(&u.pid) {
            Some("it runs clove".to_string())
        } else if u.pid <= 1 || info.as_ref().is_some_and(|i| i.uid != me) {
            Some("another user's process".to_string())
        } else {
            None
        };
        // What `stop_daemons` stops: fsmonitor, and orphans run from the clone.
        let orphan = info.as_ref().is_some_and(|i| {
            i.ppid == 1
                && i.exe.as_ref().is_some_and(|e| {
                    e.starts_with(mount) || mount.canonicalize().is_ok_and(|m| e.starts_with(m))
                })
        });
        let helper = keep.is_none()
            && (orphan
                || info
                    .as_ref()
                    .and_then(|i| i.args.as_ref())
                    .is_some_and(|a| a.iter().any(|x| x == "fsmonitor--daemon")));
        CloneProcess {
            pid: u.pid,
            ppid: info.as_ref().map_or(0, |i| i.ppid),
            label: backend::friendly_name(&command, &args),
            command,
            args,
            app,
            via,
            ports: u.ports.clone(),
            age_secs: info.and_then(|i| i.started).map(|s| now.saturating_sub(s)),
            keep,
            helper,
        }
    }

    /// `u` as a [`Holder`]; None for a helper clove stops by itself.
    fn holder(
        &mut self,
        u: &VolumeUser,
        mount: &Path,
        cwd: Option<PathBuf>,
        childless: bool,
    ) -> Option<Holder> {
        let p = self.describe(u, 0, mount);
        if p.helper {
            return None;
        }
        Some(Holder {
            pid: u.pid,
            idle_shell: childless && is_shell(&p.command),
            command: p.command,
            app: p.app,
            cwd: cwd.and_then(|d| clone_relative(mount, &d, |c| c.join(".git").exists())),
        })
    }

    /// The app over `pid` and the nearest tool between them, walking parents.
    fn owner(&mut self, pid: i32) -> (Option<String>, Option<String>) {
        let mut via = None;
        let mut cur = pid;
        for depth in 0..64 {
            let Some(i) = self.info(cur).cloned() else { break };
            if let Some(app) = i.exe.as_deref().and_then(app_name) {
                return (Some(app), via);
            }
            if depth > 0 && via.is_none() {
                via = tool_name(&program(&i));
            }
            if let Some(app) = linux_app(&i.comm) {
                return (Some(app.to_string()), via);
            }
            if i.ppid <= 1 {
                break;
            }
            cur = i.ppid;
        }
        (None, via)
    }
}

/// Program name: argv[0]'s file name (a login shell's `-zsh` as `zsh`), else
/// the kernel's name. argv[0] says `claude` where the kernel says `2.1.3`.
fn program(i: &ProcInfo) -> String {
    i.args
        .as_ref()
        .and_then(|a| a.first())
        .map(|a0| {
            let base = Path::new(a0.trim_start_matches('-'))
                .file_name()
                .map_or_else(|| a0.clone(), |n| n.to_string_lossy().into_owned());
            // A retitled process (`tmux: server`) keeps its first word.
            base.split_whitespace()
                .next()
                .unwrap_or_default()
                .trim_end_matches(':')
                .to_string()
        })
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| i.comm.clone())
}

/// The command line: program by name, home as `~`, at most 200 chars.
fn short_args(args: &[String]) -> String {
    let home = std::env::var("HOME").unwrap_or_default();
    let mut parts: Vec<String> = vec![];
    for (i, a) in args.iter().enumerate() {
        let a = if i == 0 {
            Path::new(a.trim_start_matches('-'))
                .file_name()
                .map_or_else(|| a.clone(), |n| n.to_string_lossy().into_owned())
        } else if !home.is_empty() && a.starts_with(&home) {
            format!("~{}", &a[home.len()..])
        } else {
            a.clone()
        };
        parts.push(a);
    }
    let s = parts.join(" ");
    match s.char_indices().nth(200) {
        Some((cut, _)) => format!("{}…", &s[..cut]),
        None => s,
    }
}

/// The app a macOS executable belongs to: the outermost `X.app` holding a
/// `Contents/MacOS` binary (a helper inside `Visual Studio Code.app` is VS
/// Code). Tools shipped inside an app (Xcode's git) are not apps.
fn app_name(exe: &Path) -> Option<String> {
    let s = exe.to_str()?;
    if !s.contains(".app/Contents/MacOS/") {
        return None;
    }
    let first = exe
        .components()
        .find_map(|c| c.as_os_str().to_str()?.strip_suffix(".app"))?;
    Some(
        match first {
            "Rex Server" => "Rex",
            "iTerm" => "iTerm2",
            other => other,
        }
        .to_string(),
    )
}

/// Terminals and editors on Linux, by kernel name (cut at 15 chars).
fn linux_app(comm: &str) -> Option<&'static str> {
    if !cfg!(target_os = "linux") {
        return None;
    }
    Some(match comm {
        "gnome-terminal-" => "GNOME Terminal",
        "konsole" => "Konsole",
        "kitty" => "kitty",
        "alacritty" => "Alacritty",
        "wezterm-gui" => "WezTerm",
        "ghostty" => "Ghostty",
        "foot" => "foot",
        "xterm" => "xterm",
        "tilix" => "Tilix",
        "terminator" => "Terminator",
        "code" => "VS Code",
        "cursor" => "Cursor",
        "zed" | "zed-editor" => "Zed",
        _ => return None,
    })
}

/// A tool that hosts shells between a process and its app.
fn tool_name(program: &str) -> Option<String> {
    let name = match program {
        "claude" | "codex" | "opencode" | "aider" | "gemini" | "cursor-agent" | "amp" => program,
        "tmux" => "tmux",
        "zellij" | "screen" | "nvim" | "vim" | "emacs" => program,
        "sshd" | "sshd-session" => "ssh",
        "mosh-server" => "mosh",
        _ => return None,
    };
    Some(name.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(ppid: i32, comm: &str, exe: &str, args: Option<&[&str]>) -> ProcInfo {
        ProcInfo {
            ppid,
            // SAFETY: getuid has no preconditions.
            uid: unsafe { libc::getuid() },
            comm: comm.into(),
            exe: Some(PathBuf::from(exe)),
            started: Some(100),
            args: args.map(|a| a.iter().map(|s| s.to_string()).collect()),
        }
    }

    fn tree(procs: Vec<(i32, ProcInfo)>) -> Tree {
        Tree {
            seen: procs.into_iter().map(|(p, i)| (p, Some(i))).collect(),
            mine: Some(vec![9999]),
        }
    }

    #[test]
    fn names_apps_from_bundles() {
        let app = |p: &str| app_name(Path::new(p));
        assert_eq!(
            app("/Applications/Ghostty.app/Contents/MacOS/ghostty").as_deref(),
            Some("Ghostty")
        );
        assert_eq!(
            app("/Applications/Visual Studio Code.app/Contents/Frameworks/Code Helper (Plugin).app/Contents/MacOS/Code Helper (Plugin)")
                .as_deref(),
            Some("Visual Studio Code")
        );
        assert_eq!(
            app("/Users/a/Library/Application Support/com.superlogical.rex/RexServer/Versions/Current/Rex Server.app/Contents/MacOS/rex")
                .as_deref(),
            Some("Rex")
        );
        assert_eq!(
            app("/Applications/iTerm.app/Contents/MacOS/iTerm2").as_deref(),
            Some("iTerm2")
        );
        assert_eq!(
            app("/Applications/Xcode.app/Contents/Developer/usr/bin/git"),
            None
        );
        assert_eq!(app("/bin/zsh"), None);
    }

    #[test]
    fn finds_the_app_and_the_tool_in_between() {
        // node → zsh → claude → zsh → login (root: no args) → Ghostty
        let mut t = tree(vec![
            (
                50,
                info(
                    40,
                    "node",
                    "/nix/store/x-node/bin/node",
                    Some(&["node", "server.js"]),
                ),
            ),
            (40, info(30, "zsh", "/bin/zsh", Some(&["/bin/zsh"]))),
            (
                30,
                info(
                    20,
                    "2.1.331",
                    "/Users/a/.local/share/claude/versions/2.1.331",
                    Some(&["claude"]),
                ),
            ),
            (20, info(10, "zsh", "/bin/zsh", Some(&["-zsh"]))),
            (10, info(5, "login", "/usr/bin/login", None)),
            (
                5,
                info(
                    1,
                    "ghostty",
                    "/Applications/Ghostty.app/Contents/MacOS/ghostty",
                    Some(&["ghostty"]),
                ),
            ),
        ]);
        let u = VolumeUser {
            pid: 50,
            command: "node".into(),
            ports: vec![3000],
        };
        let p = t.describe(&u, 160, Path::new("/mnt/c"));
        assert_eq!(p.app.as_deref(), Some("Ghostty"));
        assert_eq!(p.via.as_deref(), Some("claude"));
        assert_eq!((p.command.as_str(), p.args.as_str()), ("node", "node server.js"));
        assert_eq!((p.ppid, p.age_secs, p.ports.clone()), (40, Some(60), vec![3000]));
        assert_eq!(p.keep, None);
        // A daemon under launchd: no app.
        let mut t = tree(vec![(
            7,
            info(
                1,
                "git",
                "/usr/bin/git",
                Some(&["git", "fsmonitor--daemon", "run"]),
            ),
        )]);
        let p = t.describe(
            &VolumeUser {
                pid: 7,
                command: "git".into(),
                ..Default::default()
            },
            0,
            Path::new("/mnt/c"),
        );
        assert_eq!((p.app, p.via, p.label.as_str()), (None, None, "git fsmonitor"));
        assert!(p.helper, "clove stops fsmonitor itself");
        // An orphan run from the clone is a helper; one from elsewhere isn't.
        let mut t = tree(vec![
            (
                8,
                info(
                    1,
                    "turbo",
                    "/mnt/c/node_modules/.bin/turbo",
                    Some(&["turbo", "daemon"]),
                ),
            ),
            (9, info(1, "zsh", "/bin/zsh", Some(&["-zsh"]))),
        ]);
        let at = |t: &mut Tree, pid| {
            t.describe(
                &VolumeUser {
                    pid,
                    ..Default::default()
                },
                0,
                Path::new("/mnt/c"),
            )
            .helper
        };
        assert!(at(&mut t, 8));
        assert!(!at(&mut t, 9));
    }

    #[test]
    fn a_busy_clone_names_the_terminal_and_the_folder() {
        // zsh → login (root: no args) → Ghostty, as a Ghostty tab is.
        let mut t = tree(vec![
            (71193, info(71192, "zsh", "/bin/zsh", Some(&["-zsh"]))),
            (71192, info(5, "login", "/usr/bin/login", None)),
            (
                5,
                info(
                    1,
                    "ghostty",
                    "/Applications/Ghostty.app/Contents/MacOS/ghostty",
                    Some(&["ghostty"]),
                ),
            ),
            (
                80,
                info(1, "node", "/usr/local/bin/node", Some(&["node", "dev.js"])),
            ),
        ]);
        let mount = Path::new("/c/my-feature");
        let user = |pid| VolumeUser {
            pid,
            command: "x".into(),
            ..Default::default()
        };
        let h = t
            .holder(
                &user(71193),
                mount,
                Some("/c/my-feature/app/packages/api".into()),
                true,
            )
            .unwrap();
        assert_eq!(h.app.as_deref(), Some("Ghostty"));
        assert!(h.idle_shell);
        assert_eq!(
            h.sentence(),
            "a Ghostty terminal is open in it (zsh, pid 71193, in app/packages/api)"
        );
        assert_eq!(h.short(), "Ghostty · zsh 71193");
        let busy = Holder {
            idle_shell: false,
            cwd: Some(String::new()),
            ..h.clone()
        };
        assert_eq!(
            busy.sentence(),
            "a Ghostty terminal is running something in it (zsh, pid 71193)"
        );
        let node = t.holder(&user(80), mount, None, true).unwrap();
        assert!(!node.idle_shell);
        assert_eq!(node.sentence(), "node is using it (pid 80)");
        assert_eq!(
            busy_reason(&[h, node]),
            "a Ghostty terminal is open in it (zsh, pid 71193, in app/packages/api), and 1 other process uses it"
        );
        assert_eq!(busy_reason(&[]), "a shell, editor or dev server is using it");
    }

    #[test]
    fn folders_are_relative_to_the_checkout() {
        let m = Path::new("/c/my-feature");
        let checkout = |p: &Path| p == Path::new("/c/my-feature/app");
        let rel = |cwd: &str| clone_relative(m, Path::new(cwd), checkout);
        assert_eq!(
            rel("/c/my-feature/app/packages/api").as_deref(),
            Some("packages/api")
        );
        assert_eq!(rel("/c/my-feature/app").as_deref(), Some(""));
        assert_eq!(rel("/c/my-feature/.fseventsd").as_deref(), Some(".fseventsd"));
        assert_eq!(rel("/elsewhere"), None);
    }

    #[test]
    fn keeps_clove_its_parents_and_other_users() {
        let mut t = tree(vec![
            (9999, info(20, "clove", "/x/clove", Some(&["clove", "ps"]))),
            (20, info(1, "zsh", "/bin/zsh", Some(&["-zsh"]))),
            (
                30,
                info(1, "clove-desktop", "/x/clove-desktop", Some(&["clove-desktop"])),
            ),
            (
                40,
                ProcInfo {
                    uid: 0,
                    ..info(1, "cron", "/usr/sbin/cron", None)
                },
            ),
        ]);
        // clove (9999) runs under the zsh (20).
        t.mine = Some(vec![9999, 20]);
        let keep = |t: &mut Tree, pid: i32| {
            t.describe(
                &VolumeUser {
                    pid,
                    ..Default::default()
                },
                0,
                Path::new("/mnt/c"),
            )
            .keep
        };
        assert_eq!(keep(&mut t, 9999).as_deref(), Some("clove itself"));
        assert_eq!(keep(&mut t, 20).as_deref(), Some("it runs clove"));
        assert_eq!(keep(&mut t, 30).as_deref(), Some("clove itself"));
        assert_eq!(keep(&mut t, 40).as_deref(), Some("another user's process"));
    }

    #[test]
    fn shortens_command_lines() {
        let home = std::env::var("HOME").unwrap();
        let a = vec![
            "/nix/store/abc-node/bin/node".to_string(),
            format!("{home}/src/app/node_modules/.bin/next"),
            "dev".into(),
        ];
        assert_eq!(short_args(&a), "node ~/src/app/node_modules/.bin/next dev");
        assert_eq!(short_args(&["-zsh".into()]), "zsh");
        assert!(short_args(&["x".repeat(300)]).ends_with('…'));
        assert_eq!(
            program(&info(1, "2.1.3", "/v/2.1.3", Some(&["claude", "--resume"]))),
            "claude"
        );
        assert_eq!(program(&info(1, "cron", "/usr/sbin/cron", None)), "cron");
    }

    #[test]
    fn stops_only_what_uses_the_folder() {
        // Linux scans folders; macOS needs a mounted volume (tests/e2e.rs).
        if !cfg!(target_os = "linux") {
            return;
        }
        let d = tempfile::tempdir().unwrap();
        let mut child = std::process::Command::new("sleep")
            .arg("30")
            .current_dir(d.path())
            .spawn()
            .unwrap();
        let pid = child.id() as i32;
        let found = backend::users_of(&[d.path().to_path_buf()]).remove(0);
        assert!(found.iter().any(|u| u.pid == pid));
        let reaper = std::thread::spawn(move || child.wait());
        assert!(wait_exit(&[pid], Duration::from_millis(10)).contains(&pid));
        unsafe { libc::kill(pid, libc::SIGTERM) };
        let _ = reaper.join();
        assert!(wait_exit(&[pid], Duration::from_secs(2)).is_empty());
    }
}
