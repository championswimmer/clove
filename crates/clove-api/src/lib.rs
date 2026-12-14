//! What the desktop app asks of clove, by command name with JSON arguments.
//! The app calls [`dispatch`] in process for this computer, and through
//! `ssh <machine> clove serve --stdio` ([`serve`]) for another one.

pub mod client;
pub mod commands;
pub mod install;
pub mod ops;
pub mod serve;

use anyhow::Context;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

/// Bumped when a command's arguments or results change shape, so an app
/// and a remote clove that disagree say so instead of failing oddly.
pub const PROTOCOL: u32 = 1;

/// Where events go: the app's windows, or the serve connection.
pub trait Sink: Send + Sync {
    fn emit(&self, event: &str, payload: Value);
}

pub fn json<T: Serialize>(v: &T) -> Value {
    serde_json::to_value(v).unwrap_or(Value::Null)
}

/// An error as the app gets it. `kind` names a refusal the UI acts on
/// (`busy`, `in_use`) and `users` who holds the clone; None for the rest.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CmdError {
    pub kind: Option<String>,
    pub message: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub users: Vec<String>,
}

impl From<anyhow::Error> for CmdError {
    fn from(e: anyhow::Error) -> Self {
        let refusal = clove_core::Refusal::of(&e);
        Self {
            kind: refusal.map(|r| r.kind().to_string()),
            message: clove_core::user_message(&e),
            users: refusal.map(|r| r.users()).unwrap_or_default(),
        }
    }
}

impl From<String> for CmdError {
    fn from(message: String) -> Self {
        Self {
            kind: None,
            message,
            users: vec![],
        }
    }
}

/// Who answers: sent first by `clove serve`, so the app can check the
/// protocol and show which machine and version it talks to.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Hello {
    pub protocol: u32,
    pub version: String,
    pub os: String,
    pub host: String,
    pub home: PathBuf,
}

pub fn hello() -> Hello {
    Hello {
        protocol: PROTOCOL,
        version: env!("CARGO_PKG_VERSION").to_string(),
        os: std::env::consts::OS.to_string(),
        host: std::process::Command::new("hostname")
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .unwrap_or_default(),
        home: clove_core::util::home(),
    }
}

macro_rules! table {
    ($( $name:ident ( $($arg:ident : $ty:ty),* ) ),* $(,)?) => {
        /// Every command [`dispatch`] answers.
        pub const COMMANDS: &[&str] = &["session_watch", "start_op", "cleanup", $(stringify!($name)),*];

        fn plain(cmd: &str, args: Value) -> Option<anyhow::Result<Value>> {
            Some(match cmd {
                $(stringify!($name) => (|| {
                    #[derive(Deserialize)]
                    #[serde(rename_all = "camelCase")]
                    struct Args { $($arg: $ty),* }
                    #[allow(unused_variables)]
                    let a: Args = serde_json::from_value(args)
                        .with_context(|| format!("arguments for {}", stringify!($name)))?;
                    Ok(serde_json::to_value(commands::$name($(a.$arg),*)?)?)
                })(),)*
                _ => return None,
            })
        }
    };
}

table! {
    repo_list(),
    set_repo_order(roots: Vec<PathBuf>),
    repos(),
    forget_cache(),
    repo_status(root: PathBuf),
    clones(root: PathBuf, status: bool),
    worktrees(root: PathBuf, status: bool),
    refs(root: PathBuf),
    doctor_machine(),
    doctor_repo(root: PathBuf),
    gc(root: PathBuf, apply: bool),
    mount_clone(root: PathBuf, name: String),
    unmount_clone(root: PathBuf, name: String, force: bool),
    rename_clone(root: PathBuf, name: String, new_name: String, keep_branch: bool, force: bool),
    clone_groups(root: PathBuf),
    set_group(root: PathBuf, clones: Vec<String>, group: Option<String>),
    rename_group(root: PathBuf, name: String, new_name: String),
    set_group_color(root: PathBuf, name: String, color: String),
    ungroup(root: PathBuf, name: String),
    discover(dir: PathBuf),
    repo_candidates(),
    init_preview(dir: PathBuf),
    repo_config(root: PathBuf),
    config_set(root: PathBuf, layer: clove_core::settings::Layer, key: String, value: Option<String>),
    ensure_config(path: PathBuf),
    service_status(),
    service_set(install: bool),
    agents_status(),
    agents_update(),
    agents_set(install: bool),
    history(limit: usize),
    trash(),
    trash_restore(root: PathBuf, query: String, as_name: Option<String>),
    trash_purge(root: PathBuf, id: String),
    trash_empty(root: PathBuf, older_than: Option<u64>),
    deinit_plan(root: PathBuf),
    stats(limit: usize),
    disk_usage(root: PathBuf),
    disk_usage_all(),
    disk_usage_inside(root: PathBuf, what: String),
    prs(root: PathBuf),
    branch_candidates(root: PathBuf),
    check_prs(root: PathBuf, force: bool),
    cancel_refresh(root: PathBuf),
    refresh_progress(root: PathBuf),
    refresh_log(root: PathBuf, lines: usize),
    cleanup_cached(root: PathBuf),
    shell_status(),
    shell_install(),
    clone_diff(root: PathBuf, name: String),
    clone_file(root: PathBuf, name: String, rev: Option<String>, path: String),
    list_checkpoints(root: PathBuf, name: String),
    clone_env(root: PathBuf, name: String),
    checkpoint_clone(root: PathBuf, name: String, label: Option<String>),
    drop_checkpoint(root: PathBuf, name: String, id: String),
    clone_processes(root: PathBuf),
    stop_processes(root: PathBuf, name: String, pids: Option<Vec<i32>>, kill: bool),
    session_sources(),
    clone_sessions(root: PathBuf),
    setup_suggestions(root: PathBuf),
    apply_suggestion(root: PathBuf, name: String),
    session_conversation(id: String, end: Option<usize>, limit: usize, start: Option<usize>),
    session_unwatch(id: String),
    session_paths(cwd: PathBuf, paths: Vec<String>),
    resume_plan(id: String),
    resolve_plan(root: PathBuf, name: String),
}

/// Runs one command; blocking, so callers keep it off UI threads.
pub fn dispatch(cmd: &str, args: Value, sink: &Arc<dyn Sink>) -> Result<Value, CmdError> {
    let args = if args.is_null() {
        Value::Object(Default::default())
    } else {
        args
    };
    let res = match cmd {
        "session_watch" | "start_op" => (|| {
            #[derive(Deserialize)]
            struct A {
                id: Option<String>,
                op: Option<ops::OpRequest>,
            }
            let a: A = serde_json::from_value(args).with_context(|| format!("arguments for {cmd}"))?;
            Ok(match (a.id, a.op) {
                (Some(id), _) if cmd == "session_watch" => json(&commands::session_watch(sink.clone(), id)?),
                (_, Some(op)) if cmd == "start_op" => json(&ops::start_op(sink.clone(), op)?),
                _ => anyhow::bail!("arguments for {cmd}: missing"),
            })
        })(),
        "cleanup" => (|| {
            #[derive(Deserialize)]
            struct A {
                root: PathBuf,
                apply: bool,
            }
            let a: A = serde_json::from_value(args).context("arguments for cleanup")?;
            Ok(json(&commands::cleanup(sink.clone(), a.root, a.apply)?))
        })(),
        _ => plain(cmd, args).unwrap_or_else(|| Err(anyhow::anyhow!("clove doesn't know the command {cmd}"))),
    };
    res.map_err(CmdError::from)
}

/// Emits `repos-changed` when a known repo changes on disk (clones added or
/// removed by any tool, golden refreshes, fetches, PR checks), so views
/// refetch at once and otherwise poll slowly. Targets are resynced after each
/// change and every 15s, to pick up new repos and clones.
pub fn watch_repos(sink: Arc<dyn Sink>) {
    let (tx, rx) = std::sync::mpsc::channel::<bool>();
    let Ok(watcher) = clove_core::watch::Watcher::new(move |c| {
        // Edits in a working tree only touch clone and worktree lists.
        sink.emit("repos-changed", serde_json::json!({ "treesOnly": c.trees_only }));
        let _ = tx.send(c.trees_only);
    }) else {
        return;
    };
    std::thread::spawn(move || {
        let mut resync = true;
        loop {
            if resync {
                watcher.sync(clove_core::watch::all_targets());
            }
            match rx.recv_timeout(Duration::from_secs(15)) {
                // Edits in a tree add nothing to watch.
                Ok(trees_only) => resync = !trees_only,
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => resync = true,
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return,
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Quiet;
    impl Sink for Quiet {
        fn emit(&self, _: &str, _: Value) {}
    }

    #[test]
    fn a_refusal_reaches_the_app_with_its_kind_and_users() {
        let busy = clove_core::Refusal::Busy {
            users: vec![clove_core::backend::VolumeUser {
                pid: 12,
                command: "zsh".into(),
                ports: vec![],
            }],
            holders: vec![],
        };
        let tool: anyhow::Result<()> = Err(anyhow::anyhow!("diskutil eject failed: dissented by PID 12"));
        let e: CmdError = tool.context(busy).context("rewind").unwrap_err().into();
        assert_eq!(
            serde_json::to_value(e).unwrap(),
            serde_json::json!({
                "kind": "busy",
                "message": "rewind: in use by zsh (pid 12); close it or pass --force",
                "users": ["zsh (pid 12)"],
            })
        );
        let other: CmdError = anyhow::anyhow!("no such clone").into();
        assert_eq!(
            serde_json::to_value(other).unwrap(),
            serde_json::json!({ "kind": null, "message": "no such clone" })
        );
    }

    #[test]
    fn unknown_commands_and_bad_arguments_fail_with_a_message() {
        let sink: Arc<dyn Sink> = Arc::new(Quiet);
        let e = dispatch("nope", Value::Null, &sink).unwrap_err();
        assert_eq!(e.message, "clove doesn't know the command nope");
        let e = dispatch("repo_status", serde_json::json!({}), &sink).unwrap_err();
        assert!(
            e.message.starts_with("arguments for repo_status"),
            "{}",
            e.message
        );
    }

    #[test]
    fn camel_case_arguments_reach_snake_case_parameters() {
        let sink: Arc<dyn Sink> = Arc::new(Quiet);
        let e = dispatch(
            "rename_clone",
            serde_json::json!({"root": "/nowhere", "name": "a", "newName": "b", "keepBranch": true, "force": false}),
            &sink,
        )
        .unwrap_err();
        assert!(!e.message.starts_with("arguments"), "{}", e.message);
    }
}
