//! Tauri commands. clove's own commands go through [`call`], to this
//! computer's clove in process or to another machine's over ssh
//! ([`crate::remote`]); the rest act on this computer: opening apps and
//! terminals, the clipboard, the machine list. Blocking work runs on the
//! blocking pool so the webview never waits on the main thread.

use crate::remote;
use clove_api::{CmdError, Sink};
use clove_core::machines::{self, Machine, sh_quote};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Emitter, Manager};

pub type CmdResult<T> = Result<T, CmdError>;

/// Runs blocking work off the async runtime and flattens the error for the frontend.
pub async fn block<T: Send + 'static>(
    f: impl FnOnce() -> anyhow::Result<T> + Send + 'static,
) -> CmdResult<T> {
    tauri::async_runtime::spawn_blocking(f)
        .await
        .map_err(|e| e.to_string())?
        .map_err(CmdError::from)
}

/// The machine the windows show: None for this computer.
#[derive(Default)]
pub struct Active(pub Mutex<Option<String>>);

pub fn is_active(app: &AppHandle, machine: Option<&str>) -> bool {
    app.state::<Active>()
        .0
        .lock()
        .map(|a| a.as_deref() == machine)
        .unwrap_or(true)
}

/// Events from one machine reach the windows while it is the one they show.
pub struct WindowSink {
    pub app: AppHandle,
    pub machine: Option<String>,
}

impl Sink for WindowSink {
    fn emit(&self, event: &str, payload: Value) {
        if is_active(&self.app, self.machine.as_deref()) {
            let _ = self.app.emit(event, payload);
        }
    }
}

/// One of clove's commands (see `clove_api::COMMANDS`), on this computer
/// when `machine` is null, else on that machine.
#[tauri::command]
pub async fn call(
    app: AppHandle,
    machine: Option<String>,
    cmd: String,
    args: Value,
) -> Result<Value, CmdError> {
    tauri::async_runtime::spawn_blocking(move || run(&app, machine.as_deref(), &cmd, args))
        .await
        .map_err(|e| CmdError::from(e.to_string()))?
}

pub fn run(app: &AppHandle, machine: Option<&str>, cmd: &str, args: Value) -> Result<Value, CmdError> {
    match machine {
        None => {
            let sink: Arc<dyn Sink> = Arc::new(WindowSink {
                app: app.clone(),
                machine: None,
            });
            clove_api::dispatch(cmd, args, &sink)
        }
        Some(m) => remote::client(app, m).map_err(CmdError::from)?.call(cmd, args),
    }
}

fn run_as<T: serde::de::DeserializeOwned>(
    app: &AppHandle,
    machine: Option<&str>,
    cmd: &str,
    args: Value,
) -> anyhow::Result<T> {
    let v = run(app, machine, cmd, args).map_err(|e| anyhow::anyhow!(e.message))?;
    Ok(serde_json::from_value(v)?)
}

// ---- machines ----

#[tauri::command]
pub async fn machines() -> CmdResult<Vec<Machine>> {
    block(machines::list).await
}

/// Adds a machine, or saves one under `previous` (renaming it when the
/// name changed).
#[tauri::command]
pub async fn machine_save(
    app: AppHandle,
    previous: Option<String>,
    machine: Machine,
) -> CmdResult<Vec<Machine>> {
    block(move || {
        let m = Machine {
            name: machine.name.trim().to_string(),
            ssh: machine.ssh.trim().to_string(),
            clove: machine.clove.filter(|c| !c.trim().is_empty()),
            icon: machine.icon.filter(|c| !c.trim().is_empty()),
            color: machine.color.filter(|c| !c.trim().is_empty()),
        };
        if let Some(p) = &previous {
            remote::forget(&app, p);
        }
        machines::save_as(previous.as_deref(), m)?;
        machines::list()
    })
    .await
}

#[tauri::command]
pub async fn machine_remove(app: AppHandle, name: String) -> CmdResult<Vec<Machine>> {
    block(move || {
        remote::forget(&app, &name);
        machines::remove(&name)?;
        machines::list()
    })
    .await
}

/// Installs clove's latest release on the machine over ssh.
#[tauri::command]
pub async fn machine_install(app: AppHandle, name: String) -> CmdResult<Vec<Machine>> {
    block(move || {
        remote::forget(&app, &name);
        clove_api::install::install(&name, None)?;
        machines::list()
    })
    .await
}

/// Connects (or reuses the connection) and returns who answered.
#[tauri::command]
pub async fn machine_connect(app: AppHandle, name: String) -> CmdResult<clove_api::Hello> {
    block(move || Ok(remote::client(&app, &name)?.hello.clone())).await
}

/// Which machine the windows show; events from the others are dropped.
#[tauri::command]
pub fn set_active_machine(app: AppHandle, machine: Option<String>) {
    if let Ok(mut a) = app.state::<Active>().0.lock() {
        *a = machine;
    }
}

fn machine(name: Option<&str>) -> anyhow::Result<Option<Machine>> {
    name.map(machines::get).transpose()
}

// ---- this computer ----

#[tauri::command]
pub async fn installed_apps() -> CmdResult<Vec<String>> {
    block(|| Ok(clove_core::open_with::installed())).await
}

/// An installed editor's or terminal's own icon, as a data URL.
#[tauri::command]
pub async fn app_icon(app: AppHandle, id: String) -> CmdResult<Option<String>> {
    let cache = app
        .path()
        .app_cache_dir()
        .map_err(|e| e.to_string())?
        .join("app-icons");
    block(move || Ok(crate::app_icon::icon(&id, &cache))).await
}

/// Opens a web link in the default browser. Only http(s): links come from
/// agent logs, so other schemes (file:, app handlers) are refused.
#[tauri::command]
pub async fn open_url(url: String) -> CmdResult<()> {
    block(move || {
        let lower = url.to_ascii_lowercase();
        if !(lower.starts_with("https://") || lower.starts_with("http://")) {
            anyhow::bail!("not a web link: {url}");
        }
        open_link(&url)
    })
    .await
}

fn open_link(url: &str) -> anyhow::Result<()> {
    let opener = if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    clove_core::util::output(Command::new(opener).arg(url))?;
    Ok(())
}

/// Opens a folder in an editor, a terminal, or the file manager (`finder`).
/// On another machine: editors through their SSH remote, terminals through
/// `ssh -t`; the file manager and the local-only editors can't reach it.
#[tauri::command]
pub async fn open_in(path: PathBuf, app: String, machine: Option<String>) -> CmdResult<()> {
    block(move || match self::machine(machine.as_deref())? {
        None => clove_core::open_with::open(&path, &app),
        Some(m) => open_remote(&m, &path, &app),
    })
    .await
}

fn open_remote(m: &Machine, path: &Path, app: &str) -> anyhow::Result<()> {
    let p = path.to_string_lossy();
    if let Some(a) = clove_core::open_with::APPS
        .iter()
        .find(|a| a.id == app && !a.remote)
    {
        anyhow::bail!("{} can't open folders on another machine", a.label);
    }
    match app {
        // VS Code and its forks, each through its own URL scheme.
        "vscode" | "vscode-insiders" | "cursor" | "windsurf" | "vscodium" => {
            open_link(&format!("{app}://vscode-remote/ssh-remote+{}{p}", m.ssh))
        }
        "zed" => {
            let cli = if cfg!(target_os = "macos") {
                PathBuf::from("/Applications/Zed.app/Contents/MacOS/cli")
            } else {
                clove_core::util::which("zed")
                    .or_else(|| clove_core::util::which("zeditor"))
                    .ok_or_else(|| anyhow::anyhow!("zed isn't installed"))?
            };
            Command::new(cli).arg(format!("ssh://{}{p}", m.ssh)).spawn()?;
            Ok(())
        }
        "finder" => anyhow::bail!("{} is on {}: the file manager here can't open it", p, m.name),
        terminal => ssh_in_terminal(
            m,
            terminal,
            &format!("cd {} && exec \"${{SHELL:-/bin/sh}}\" -l", sh_quote(&p)),
            "shell",
        ),
    }
}

/// Opens `terminal` here running `remote` on the machine through `ssh -t`.
fn ssh_in_terminal(m: &Machine, terminal: &str, remote: &str, label: &str) -> anyhow::Result<()> {
    let script = format!(
        "#!/bin/sh\nexec ssh -t {} -- {}\n",
        sh_quote(&m.ssh),
        sh_quote(remote)
    );
    let path = write_script(&format!("{}-{label}", m.name), &script)?;
    clove_core::open_with::run_in_terminal(terminal, &clove_core::util::home(), &path)
}

fn write_script(name: &str, body: &str) -> anyhow::Result<PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    let dir = std::env::temp_dir().join(format!("clove-scripts-{}", std::process::id()));
    std::fs::create_dir_all(&dir)?;
    let safe: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' {
                c
            } else {
                '-'
            }
        })
        .collect();
    let path = dir.join(format!("{safe}.command"));
    std::fs::write(&path, body)?;
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))?;
    Ok(path)
}

fn login_shell() -> &'static str {
    if cfg!(target_os = "macos") {
        "/bin/zsh"
    } else {
        "/bin/sh"
    }
}

#[derive(serde::Deserialize)]
struct ResolvePlan {
    cwd: PathBuf,
    resolver: String,
    prompt: String,
}

/// Opens the user's terminal in a clone stopped on conflicts, with the
/// resolver (`update.resolver`) started there with clove's prompt. Runs
/// through the login shell, so the resolver is found on the user's PATH.
#[tauri::command]
pub async fn resolve_in_terminal(
    app: AppHandle,
    root: PathBuf,
    name: String,
    terminal: String,
    machine: Option<String>,
) -> CmdResult<()> {
    block(move || {
        let plan: ResolvePlan = run_as(
            &app,
            machine.as_deref(),
            "resolve_plan",
            serde_json::json!({ "root": root, "name": name }),
        )?;
        if let Some(m) = self::machine(machine.as_deref())? {
            let inner = format!(
                "{} \"$(printf %s {} | base64 -d)\"",
                plan.resolver,
                base64(&plan.prompt)
            );
            let remote = format!(
                "cd {} && exec \"${{SHELL:-/bin/sh}}\" -ilc {}",
                sh_quote(&plan.cwd.to_string_lossy()),
                sh_quote(&inner)
            );
            return ssh_in_terminal(&m, &terminal, &remote, &format!("resolve-{name}"));
        }
        let q = |p: &Path| sh_quote(&p.to_string_lossy());
        let prompt_file = write_script(&format!("{name}-prompt"), &plan.prompt)?;
        let script = format!(
            "#!/bin/sh\ncd {} || exit 1\nexec \"${{SHELL:-{}}}\" -ilc '{} \"$(cat \"$0\")\"' {}\n",
            q(&plan.cwd),
            login_shell(),
            plan.resolver.replace('\'', r"'\''"),
            q(&prompt_file)
        );
        let path = write_script(&format!("resolve-{name}"), &script)?;
        clove_core::open_with::run_in_terminal(&terminal, &plan.cwd, &path)
    })
    .await
}

#[cfg(target_os = "macos")]
#[tauri::command]
pub async fn copy_text(text: String) -> CmdResult<()> {
    block(move || {
        use std::io::Write;
        let mut child = Command::new("pbcopy")
            .stdin(std::process::Stdio::piped())
            .spawn()?;
        child
            .stdin
            .take()
            .ok_or_else(|| anyhow::anyhow!("pbcopy stdin"))?
            .write_all(text.as_bytes())?;
        child.wait()?;
        Ok(())
    })
    .await
}

/// Linux has no one clipboard command (X11 or Wayland), so the app holds the
/// clipboard itself, which works under both.
#[cfg(not(target_os = "macos"))]
#[tauri::command]
pub fn copy_text(app: tauri::AppHandle, text: String) -> CmdResult<()> {
    use tauri_plugin_clipboard_manager::ClipboardExt;
    Ok(app.clipboard().write_text(text).map_err(|e| e.to_string())?)
}

/// Opens a config file in the default text editor (`xdg-open` on Linux),
/// creating it from the shared template first so CLI, TUI and app start from
/// the same file. On another machine, `$EDITOR` there in a terminal here.
#[tauri::command]
pub async fn edit_config(app: AppHandle, path: PathBuf, machine: Option<String>) -> CmdResult<()> {
    block(move || {
        run(
            &app,
            machine.as_deref(),
            "ensure_config",
            serde_json::json!({ "path": path }),
        )
        .map_err(|e| anyhow::anyhow!(e.message))?;
        if let Some(m) = self::machine(machine.as_deref())? {
            let remote = format!("exec \"${{EDITOR:-vi}}\" {}", sh_quote(&path.to_string_lossy()));
            return ssh_in_terminal(&m, "terminal", &remote, "config");
        }
        if cfg!(target_os = "macos") {
            clove_core::util::output(Command::new("open").arg("-t").arg(&path))?;
            Ok(())
        } else {
            clove_core::open_with::open_default(&path)
        }
    })
    .await
}

#[derive(serde::Deserialize)]
struct ResumePlan {
    cwd: PathBuf,
    command: String,
    shell: String,
}

/// Rejoins a session in the user's terminal: its agent's resume command in
/// the folder it ran in, through the login shell so the agent is on PATH.
#[tauri::command]
pub async fn resume_session(
    app: AppHandle,
    id: String,
    terminal: String,
    machine: Option<String>,
) -> CmdResult<String> {
    block(move || {
        let plan: ResumePlan = run_as(
            &app,
            machine.as_deref(),
            "resume_plan",
            serde_json::json!({ "id": id }),
        )?;
        if let Some(m) = self::machine(machine.as_deref())? {
            let remote = format!(
                "cd {} && exec \"${{SHELL:-/bin/sh}}\" -ilc {}",
                sh_quote(&plan.cwd.to_string_lossy()),
                sh_quote(&plan.command)
            );
            ssh_in_terminal(&m, &terminal, &remote, &format!("resume-{id}"))?;
            return Ok(format!("ssh {} -- {}", m.ssh, plan.shell));
        }
        let path = write_script(&format!("resume-{id}"), &resume_script(&plan.cwd, &plan.command))?;
        clove_core::open_with::run_in_terminal(&terminal, &plan.cwd, &path)?;
        Ok(plan.shell)
    })
    .await
}

/// The script a terminal runs to resume: cd, then the agent via the login shell.
fn resume_script(cwd: &Path, cmd: &str) -> String {
    format!(
        "#!/bin/sh\ncd {} || exit 1\nexec \"${{SHELL:-{}}}\" -ilc {}\n",
        sh_quote(&cwd.to_string_lossy()),
        login_shell(),
        sh_quote(cmd)
    )
}

fn base64(s: &str) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let b = s.as_bytes();
    let mut out = String::with_capacity(b.len().div_ceil(3) * 4);
    for c in b.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            if i <= c.len() {
                out.push(T[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_script_cds_then_runs_the_agent_in_a_login_shell() {
        let s = super::resume_script("/w/it's here".as_ref(), "claude --resume s-1");
        assert!(s.contains(r"cd '/w/it'\''s here' || exit 1"), "{s}");
        assert!(s.contains("-ilc 'claude --resume s-1'"), "{s}");
    }

    #[test]
    fn base64_matches_the_standard_alphabet() {
        assert_eq!(super::base64(""), "");
        assert_eq!(super::base64("f"), "Zg==");
        assert_eq!(super::base64("fo"), "Zm8=");
        assert_eq!(super::base64("foo"), "Zm9v");
        assert_eq!(super::base64("hello, world"), "aGVsbG8sIHdvcmxk");
    }
}
