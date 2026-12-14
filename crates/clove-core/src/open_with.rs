//! The "Open in" targets: editors, terminals and the file manager. macOS
//! opens app bundles with `open -a`; Linux runs each app's command. One
//! entry per app in [`APPS`]; the file manager is `finder` on every platform.

use anyhow::{Result, bail};
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AppKind {
    Terminal,
    Editor,
}

#[derive(Debug, Serialize)]
pub struct App {
    pub id: &'static str,
    pub label: &'static str,
    pub kind: AppKind,
    /// Opens a folder on another machine: terminals through `ssh -t`,
    /// editors through their own SSH remote. JetBrains IDEs, Sublime Text
    /// and Xcode have none.
    pub remote: bool,
    /// Bundle names, first found wins.
    #[serde(skip)]
    pub mac: &'static [&'static str],
    /// Commands to look for on PATH, first found wins.
    #[serde(skip)]
    pub linux: &'static [&'static str],
}

pub const APPS: &[App] = &[
    // On Linux, "terminal" is the desktop's default terminal (see `default_terminal`).
    App {
        id: "terminal",
        label: "Terminal",
        kind: AppKind::Terminal,
        remote: true,
        mac: &["Terminal"],
        linux: &[],
    },
    App {
        id: "ghostty",
        label: "Ghostty",
        kind: AppKind::Terminal,
        remote: true,
        mac: &["Ghostty"],
        linux: &["ghostty"],
    },
    App {
        id: "iterm",
        label: "iTerm",
        kind: AppKind::Terminal,
        remote: true,
        mac: &["iTerm"],
        linux: &[],
    },
    App {
        id: "warp",
        label: "Warp",
        kind: AppKind::Terminal,
        remote: true,
        mac: &["Warp"],
        linux: &["warp-terminal"],
    },
    App {
        id: "rex",
        label: "Rex",
        kind: AppKind::Terminal,
        remote: true,
        mac: &["Rex"],
        linux: &[],
    },
    App {
        id: "kitty",
        label: "kitty",
        kind: AppKind::Terminal,
        remote: true,
        mac: &["kitty"],
        linux: &["kitty"],
    },
    App {
        id: "alacritty",
        label: "Alacritty",
        kind: AppKind::Terminal,
        remote: true,
        mac: &["Alacritty"],
        linux: &["alacritty"],
    },
    App {
        id: "wezterm",
        label: "WezTerm",
        kind: AppKind::Terminal,
        remote: true,
        mac: &["WezTerm"],
        linux: &["wezterm"],
    },
    App {
        id: "vscode",
        label: "VS Code",
        kind: AppKind::Editor,
        remote: true,
        mac: &["Visual Studio Code"],
        linux: &["code"],
    },
    App {
        id: "vscode-insiders",
        label: "VS Code Insiders",
        kind: AppKind::Editor,
        remote: true,
        mac: &["Visual Studio Code - Insiders"],
        linux: &["code-insiders"],
    },
    App {
        id: "cursor",
        label: "Cursor",
        kind: AppKind::Editor,
        remote: true,
        mac: &["Cursor"],
        linux: &["cursor"],
    },
    App {
        id: "windsurf",
        label: "Windsurf",
        kind: AppKind::Editor,
        remote: true,
        mac: &["Windsurf"],
        linux: &["windsurf"],
    },
    App {
        id: "vscodium",
        label: "VSCodium",
        kind: AppKind::Editor,
        remote: true,
        mac: &["VSCodium"],
        linux: &["codium", "vscodium"],
    },
    App {
        id: "zed",
        label: "Zed",
        kind: AppKind::Editor,
        remote: true,
        mac: &["Zed"],
        linux: &["zed", "zeditor"],
    },
    App {
        id: "sublime",
        label: "Sublime Text",
        kind: AppKind::Editor,
        remote: false,
        mac: &["Sublime Text"],
        linux: &["subl", "sublime_text"],
    },
    App {
        id: "xcode",
        label: "Xcode",
        kind: AppKind::Editor,
        remote: false,
        mac: &["Xcode"],
        linux: &[],
    },
    App {
        id: "intellij",
        label: "IntelliJ IDEA",
        kind: AppKind::Editor,
        remote: false,
        mac: &[
            "IntelliJ IDEA",
            "IntelliJ IDEA Ultimate",
            "IntelliJ IDEA CE",
            "IntelliJ IDEA Community Edition",
        ],
        linux: &["idea", "intellij-idea-ultimate", "intellij-idea-community"],
    },
    App {
        id: "goland",
        label: "GoLand",
        kind: AppKind::Editor,
        remote: false,
        mac: &["GoLand"],
        linux: &["goland"],
    },
    App {
        id: "webstorm",
        label: "WebStorm",
        kind: AppKind::Editor,
        remote: false,
        mac: &["WebStorm"],
        linux: &["webstorm"],
    },
    App {
        id: "pycharm",
        label: "PyCharm",
        kind: AppKind::Editor,
        remote: false,
        mac: &[
            "PyCharm",
            "PyCharm Professional Edition",
            "PyCharm CE",
            "PyCharm Community Edition",
        ],
        linux: &["pycharm", "pycharm-professional", "pycharm-community"],
    },
    App {
        id: "rustrover",
        label: "RustRover",
        kind: AppKind::Editor,
        remote: false,
        mac: &["RustRover"],
        linux: &["rustrover"],
    },
    App {
        id: "clion",
        label: "CLion",
        kind: AppKind::Editor,
        remote: false,
        mac: &["CLion"],
        linux: &["clion"],
    },
    App {
        id: "phpstorm",
        label: "PhpStorm",
        kind: AppKind::Editor,
        remote: false,
        mac: &["PhpStorm"],
        linux: &["phpstorm"],
    },
    App {
        id: "rubymine",
        label: "RubyMine",
        kind: AppKind::Editor,
        remote: false,
        mac: &["RubyMine"],
        linux: &["rubymine"],
    },
];

fn app(id: &str) -> Result<&'static App> {
    APPS.iter()
        .find(|a| a.id == id)
        .ok_or_else(|| anyhow::anyhow!("unknown app {id}"))
}

/// Ids of the apps installed here.
pub fn installed() -> Vec<String> {
    APPS.iter()
        .filter(|a| locate(a).is_some())
        .map(|a| a.id.to_string())
        .collect()
}

/// Opens `path` in an editor or terminal, or `finder` for the file manager.
pub fn open(path: &Path, id: &str) -> Result<()> {
    if cfg!(target_os = "macos") {
        let mut cmd = if id == "finder" {
            let mut c = Command::new("open");
            c.arg(path);
            c
        } else {
            let a = app(id)?;
            let bundle = locate(a).ok_or_else(|| anyhow::anyhow!("{} isn't installed", a.label))?;
            mac_open(a, &bundle, path)
        };
        crate::util::output(&mut cmd)?;
        return Ok(());
    }
    if id == "finder" {
        return open_default(path);
    }
    let a = app(id)?;
    let bin = locate(a).ok_or_else(|| anyhow::anyhow!("{id} isn't installed"))?;
    if a.kind == AppKind::Terminal {
        launch(&mut terminal(&bin, path, None))
    } else {
        launch(Command::new(&bin).arg(path))
    }
}

/// macOS: `open -a`, except for the terminals that ignore a folder handed to
/// them that way and take it as an argument instead.
fn mac_open(a: &App, bundle: &Path, dir: &Path) -> Command {
    let mut cmd = Command::new("open");
    match a.id {
        "kitty" | "alacritty" | "wezterm" => {
            cmd.arg("-na").arg(bundle).arg("--args");
            cmd.args(terminal(Path::new(a.id), dir, None).get_args());
        }
        _ => {
            cmd.arg("-a").arg(bundle).arg(dir);
        }
    }
    cmd
}

/// Linux: opens a file or folder with its default app (`xdg-open`).
pub fn open_default(path: &Path) -> Result<()> {
    launch(Command::new("xdg-open").arg(path))
}

/// Opens a terminal in `dir` running `script`: `terminal` when it can run a
/// command, else the default one.
pub fn run_in_terminal(id: &str, dir: &Path, script: &Path) -> Result<()> {
    if cfg!(target_os = "macos") {
        let found = app(id).ok().and_then(|a| Some((a.id, locate(a)?)));
        crate::util::output(&mut mac_run(found, dir, script))?;
        return Ok(());
    }
    let bin = app(id)
        .ok()
        .filter(|a| a.id != "warp")
        .and_then(locate)
        .or_else(default_terminal)
        .ok_or_else(|| anyhow::anyhow!("no terminal found: set $TERMINAL"))?;
    launch(&mut terminal(&bin, dir, Some(script)))
}

/// macOS: runs `script` in the installed terminal `found` (its id and
/// bundle), or in Terminal when it can't run a command (Warp).
fn mac_run(found: Option<(&str, PathBuf)>, dir: &Path, script: &Path) -> Command {
    let mut cmd = Command::new("open");
    match found {
        // Ghostty runs a command given with -e; Terminal and iTerm open a .command file.
        Some(("ghostty", b)) => {
            cmd.arg("-na").arg(b).args(["--args", "-e"]).arg(script);
        }
        Some(("iterm", b)) => {
            cmd.arg("-a").arg(b).arg(script);
        }
        Some((id @ ("kitty" | "alacritty" | "wezterm"), b)) => {
            cmd.arg("-na").arg(b).arg("--args");
            cmd.args(terminal(Path::new(id), dir, Some(script)).get_args());
        }
        // Rex opens a folder but not a script; its AppleScript `run command`
        // adds a tab to the session it shows, starting Rex if needed.
        Some(("rex", _)) => {
            cmd = Command::new("osascript");
            cmd.arg("-e").arg(format!(
                "tell application \"Rex\" to run command {} at {}",
                applescript_string(&sh_quote(&script.to_string_lossy())),
                applescript_string(&dir.to_string_lossy()),
            ));
        }
        _ => {
            cmd.args(["-a", "Terminal"]).arg(script);
        }
    }
    cmd
}

fn sh_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

fn applescript_string(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

/// Where app `a` is installed: its bundle on macOS, its command elsewhere.
pub fn locate(a: &App) -> Option<PathBuf> {
    if cfg!(target_os = "macos") {
        let home = crate::util::home();
        let dirs = [
            PathBuf::from("/Applications"),
            PathBuf::from("/System/Applications/Utilities"),
            home.join("Applications"),
        ];
        return a.mac.iter().find_map(|name| {
            dirs.iter()
                .map(|d| d.join(format!("{name}.app")))
                .find(|p| p.exists())
        });
    }
    if a.id == "terminal" {
        return default_terminal();
    }
    // JetBrains Toolbox's launchers, on PATH only when its settings say so.
    let toolbox = crate::util::home().join(".local/share/JetBrains/Toolbox/scripts");
    a.linux
        .iter()
        .find_map(|b| crate::util::which(b).or_else(|| Some(toolbox.join(b)).filter(|p| p.is_file())))
}

/// $TERMINAL, then Debian's x-terminal-emulator, then the usual desktops' own.
fn default_terminal() -> Option<PathBuf> {
    let env = std::env::var("TERMINAL").ok().filter(|t| !t.trim().is_empty());
    env.iter()
        .map(String::as_str)
        .chain([
            "x-terminal-emulator",
            "gnome-terminal",
            "ptyxis",
            "kgx",
            "konsole",
            "xfce4-terminal",
            "mate-terminal",
            "tilix",
            "xterm",
        ])
        .find_map(crate::util::which)
}

/// A terminal command that starts in `dir`, running `script` when given.
/// The working directory is also passed as the process's own, which is all
/// some terminals look at.
fn terminal(bin: &Path, dir: &Path, script: Option<&Path>) -> Command {
    let name = bin.file_name().and_then(|n| n.to_str()).unwrap_or_default();
    let mut cmd = Command::new(bin);
    cmd.current_dir(dir);
    let mut wd = |flag: &str| {
        cmd.arg(format!("{flag}={}", dir.display()));
    };
    match name {
        "gnome-terminal" | "ptyxis" | "kgx" | "xfce4-terminal" | "mate-terminal" | "tilix" | "ghostty"
        | "alacritty" => wd("--working-directory"),
        "konsole" => wd("--workdir"),
        "kitty" => wd("--directory"),
        "wezterm" => {
            cmd.args(["start", "--cwd"]).arg(dir);
        }
        _ => {}
    }
    if let Some(script) = script {
        match name {
            "gnome-terminal" | "ptyxis" | "kgx" | "wezterm" => {
                cmd.arg("--");
            }
            "xfce4-terminal" => {
                cmd.arg("-x");
            }
            "kitty" => {}
            // x-terminal-emulator must take -e (Debian policy), as xterm does.
            _ => {
                cmd.arg("-e");
            }
        }
        cmd.arg(script);
    }
    cmd
}

/// Starts a GUI app without waiting for it. A launcher that fails at once
/// (bad flag, no display) reports its error; one still running after a
/// moment counts as started, and a thread reaps it when it exits.
fn launch(cmd: &mut Command) -> Result<()> {
    use std::process::Stdio;
    use std::time::{Duration, Instant};
    let desc = format!("{:?}", cmd.get_program());
    // Libraries an AppImage bundles must not leak into the apps it starts.
    crate::util::scrub_appimage_env(cmd);
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| anyhow::anyhow!("running {desc}: {e}"))?;
    let start = Instant::now();
    while start.elapsed() < Duration::from_millis(400) {
        if let Some(status) = child.try_wait()? {
            if status.success() {
                return Ok(());
            }
            let mut err = String::new();
            if let Some(mut e) = child.stderr.take() {
                use std::io::Read;
                let _ = e.read_to_string(&mut err);
            }
            bail!("{desc} failed ({status}): {}", err.trim());
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    // Stop holding its stderr, so a chatty app never blocks on a full pipe.
    drop(child.stderr.take());
    std::thread::spawn(move || child.wait());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(c: &Command) -> Vec<String> {
        c.get_args().map(|a| a.to_string_lossy().into_owned()).collect()
    }

    #[test]
    fn terminals_start_in_the_clone() {
        let dir = Path::new("/w/feat");
        let gnome = terminal(Path::new("/usr/bin/gnome-terminal"), dir, None);
        assert_eq!(args(&gnome), ["--working-directory=/w/feat"]);
        assert_eq!(gnome.get_current_dir(), Some(dir));
        let wez = terminal(Path::new("/usr/bin/wezterm"), dir, None);
        assert_eq!(args(&wez), ["start", "--cwd", "/w/feat"]);
        // Unknown terminals get only the process's working directory.
        assert!(args(&terminal(Path::new("/usr/bin/x-terminal-emulator"), dir, None)).is_empty());
    }

    #[test]
    fn terminals_run_the_resolver_script() {
        let (dir, s) = (Path::new("/w"), Some(Path::new("/tmp/r.command")));
        let t = |b: &str| args(&terminal(Path::new(b), dir, s));
        assert_eq!(
            t("gnome-terminal"),
            ["--working-directory=/w", "--", "/tmp/r.command"]
        );
        assert_eq!(t("konsole"), ["--workdir=/w", "-e", "/tmp/r.command"]);
        assert_eq!(t("kitty"), ["--directory=/w", "/tmp/r.command"]);
        assert_eq!(
            t("xfce4-terminal"),
            ["--working-directory=/w", "-x", "/tmp/r.command"]
        );
        assert_eq!(t("x-terminal-emulator"), ["-e", "/tmp/r.command"]);
    }

    #[test]
    fn macos_terminals_take_the_folder_as_an_argument() {
        let (dir, b) = (Path::new("/w/feat"), Path::new("/Applications/X.app"));
        let open = |id| args(&mac_open(app(id).unwrap(), b, dir));
        assert_eq!(open("goland"), ["-a", "/Applications/X.app", "/w/feat"]);
        assert_eq!(open("rex"), ["-a", "/Applications/X.app", "/w/feat"]);
        assert_eq!(
            open("kitty"),
            ["-na", "/Applications/X.app", "--args", "--directory=/w/feat"]
        );
        assert_eq!(
            open("alacritty"),
            [
                "-na",
                "/Applications/X.app",
                "--args",
                "--working-directory=/w/feat"
            ]
        );
        assert_eq!(
            open("wezterm"),
            [
                "-na",
                "/Applications/X.app",
                "--args",
                "start",
                "--cwd",
                "/w/feat"
            ]
        );
    }

    #[test]
    fn macos_terminals_run_the_script() {
        let (dir, s) = (Path::new("/w"), Path::new("/tmp/r.command"));
        let run = |id: Option<&'static str>| {
            let c = mac_run(id.map(|i| (i, PathBuf::from("/A/T.app"))), dir, s);
            (c.get_program().to_string_lossy().into_owned(), args(&c))
        };
        assert_eq!(
            run(Some("ghostty")).1,
            ["-na", "/A/T.app", "--args", "-e", "/tmp/r.command"]
        );
        assert_eq!(run(Some("iterm")).1, ["-a", "/A/T.app", "/tmp/r.command"]);
        assert_eq!(
            run(Some("kitty")).1,
            ["-na", "/A/T.app", "--args", "--directory=/w", "/tmp/r.command"]
        );
        assert_eq!(
            run(Some("alacritty")).1,
            [
                "-na",
                "/A/T.app",
                "--args",
                "--working-directory=/w",
                "-e",
                "/tmp/r.command"
            ]
        );
        assert_eq!(
            run(Some("wezterm")).1,
            [
                "-na",
                "/A/T.app",
                "--args",
                "start",
                "--cwd",
                "/w",
                "--",
                "/tmp/r.command"
            ]
        );
        assert_eq!(
            run(Some("rex")),
            (
                "osascript".to_string(),
                vec![
                    "-e".to_string(),
                    r#"tell application "Rex" to run command "'/tmp/r.command'" at "/w""#.to_string()
                ]
            )
        );
        for fallback in [Some("warp"), None] {
            assert_eq!(run(fallback).1, ["-a", "Terminal", "/tmp/r.command"]);
        }
    }

    #[test]
    fn rex_gets_a_quoted_command_line() {
        let c = mac_run(
            Some(("rex", PathBuf::from("/A/Rex.app"))),
            Path::new("/w/a \"b\""),
            Path::new("/tmp/it's.command"),
        );
        assert_eq!(
            args(&c)[1],
            r#"tell application "Rex" to run command "'/tmp/it'\\''s.command'" at "/w/a \"b\"""#
        );
    }

    #[test]
    fn ids_are_unique_and_every_app_has_a_home() {
        let mut ids: Vec<_> = APPS.iter().map(|a| a.id).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), APPS.len());
        assert!(!ids.contains(&"finder"));
        for a in APPS {
            assert!(!a.mac.is_empty() || !a.linux.is_empty(), "{}", a.id);
            assert!(
                a.kind == AppKind::Editor || a.remote,
                "terminals reach machines through ssh: {}",
                a.id
            );
        }
    }
}
