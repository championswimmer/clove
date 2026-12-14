//! Other computers this one drives clove on, over SSH: `machines.toml` next to
//! the personal config. The app and `clove on <machine>` read it; each machine
//! runs its own clove, reached with `ssh <ssh> clove ...`.

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Machine {
    /// What the app and CLI call it.
    pub name: String,
    /// The `ssh` destination: a Host from ~/.ssh/config, or `user@host`.
    pub ssh: String,
    /// clove on that machine, when the login shell's PATH doesn't find it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clove: Option<String>,
    /// The app's icon for it (a name from its set: server, laptop, cloud...).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    /// The app's colour for it (bottle, sage, teal, blue, plum, red, amber, slate).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct File {
    #[serde(default, rename = "machine")]
    machines: Vec<Machine>,
}

pub fn path() -> PathBuf {
    crate::config::user_config_path().with_file_name("machines.toml")
}

pub fn list() -> Result<Vec<Machine>> {
    let p = path();
    let text = match std::fs::read_to_string(&p) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
        Err(e) => return Err(e).with_context(|| format!("read {}", p.display())),
    };
    let f: File = toml::from_str(&text).with_context(|| format!("parse {}", p.display()))?;
    Ok(f.machines)
}

pub fn get(name: &str) -> Result<Machine> {
    list()?.into_iter().find(|m| m.name == name).ok_or_else(|| {
        anyhow::anyhow!("no machine named {name}: add it with `clove machines add {name} <ssh>`")
    })
}

/// Adds a machine, or changes the one with that name.
pub fn add(m: Machine) -> Result<()> {
    let name = m.name.clone();
    save_as(Some(&name), m)
}

/// Saves `m` in place of the machine named `previous` (a rename when the
/// names differ), or adds it; refuses a name another machine has.
pub fn save_as(previous: Option<&str>, m: Machine) -> Result<()> {
    if m.name.trim().is_empty() || m.name == "local" {
        bail!("pick another name: `local` is this computer");
    }
    if m.ssh.trim().is_empty() || m.ssh.starts_with('-') {
        bail!("not an ssh destination: {:?}", m.ssh);
    }
    let mut all = list()?;
    if previous != Some(m.name.as_str()) && all.iter().any(|x| x.name == m.name) {
        bail!("there is already a machine named {}", m.name);
    }
    match all.iter_mut().find(|x| Some(x.name.as_str()) == previous) {
        Some(x) => *x = m,
        None => all.push(m),
    }
    save(all)
}

/// Renames a machine; false when there was none by that name.
pub fn rename(from: &str, to: &str) -> Result<bool> {
    let Some(mut m) = list()?.into_iter().find(|m| m.name == from) else {
        return Ok(false);
    };
    m.name = to.to_string();
    save_as(Some(from), m)?;
    Ok(true)
}

/// Removes a machine; false when there was none by that name.
pub fn remove(name: &str) -> Result<bool> {
    let mut all = list()?;
    let before = all.len();
    all.retain(|m| m.name != name);
    if all.len() == before {
        return Ok(false);
    }
    save(all)?;
    Ok(true)
}

fn save(machines: Vec<Machine>) -> Result<()> {
    let p = path();
    if let Some(dir) = p.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let text = format!(
        "# Machines clove drives over SSH (`clove machines`, the app's machine menu).\n\n{}",
        toml::to_string(&File { machines })?
    );
    crate::util::write_atomic(&p, text.as_bytes())
}

impl Machine {
    /// The remote command line running `clove <args>` through the login
    /// shell, so clove is found where an interactive terminal finds it.
    /// `CLOVE_ON` tells that clove the name it goes by here (the TUI shows it).
    pub fn remote_command(&self, args: &[String]) -> String {
        let clove = self.clove.as_deref().unwrap_or("clove");
        let mut line = sh_quote(clove);
        for a in args {
            line.push(' ');
            line.push_str(&sh_quote(a));
        }
        format!(
            "CLOVE_ON={} exec \"${{SHELL:-/bin/sh}}\" -lc {}",
            sh_quote(&self.name),
            sh_quote(&line)
        )
    }

    /// `ssh` running `clove <args>` there: with a terminal for people (the
    /// TUI, prompts), else without prompts (a password prompt nobody sees
    /// would hang) and with keepalives so a dead link shows. `CLOVE_SSH`
    /// replaces the ssh program.
    pub fn ssh(&self, args: &[String], tty: bool) -> std::process::Command {
        self.ssh_shell(&self.remote_command(args), tty)
    }

    /// `ssh` running a shell command line there.
    pub fn ssh_shell(&self, remote: &str, tty: bool) -> std::process::Command {
        let mut c = std::process::Command::new(std::env::var("CLOVE_SSH").unwrap_or_else(|_| "ssh".into()));
        c.arg(if tty { "-t" } else { "-T" });
        if !tty {
            c.args(["-o", "BatchMode=yes"]);
        }
        c.args(["-o", "ServerAliveInterval=15", "-o", "ServerAliveCountMax=3"]);
        c.arg(&self.ssh).arg("--").arg(remote);
        c
    }
}

/// Single-quotes a word for a POSIX shell.
pub fn sh_quote(s: &str) -> String {
    if !s.is_empty()
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_./=:@%+,".contains(c))
    {
        return s.to_string();
    }
    format!("'{}'", s.replace('\'', r"'\''"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_remote_command_runs_clove_through_the_login_shell() {
        let m = Machine {
            name: "lab".into(),
            ssh: "beelink".into(),
            clove: None,
            icon: None,
            color: None,
        };
        assert_eq!(
            m.remote_command(&["serve".into(), "--stdio".into()]),
            r#"CLOVE_ON=lab exec "${SHELL:-/bin/sh}" -lc 'clove serve --stdio'"#
        );
        // Quoted twice, for ssh's shell then the login shell: run both.
        let line = m.remote_command(&["it's".into()]).replace("clove ", "printf %s ");
        let out = std::process::Command::new("sh")
            .arg("-c")
            .arg(line)
            .env("SHELL", "/bin/sh")
            .output()
            .unwrap();
        assert_eq!(String::from_utf8_lossy(&out.stdout), "it's");
    }

    #[test]
    fn quoting_leaves_plain_words_alone() {
        assert_eq!(sh_quote("/home/me/x"), "/home/me/x");
        assert_eq!(sh_quote("a b"), "'a b'");
        assert_eq!(sh_quote(""), "''");
    }
}
