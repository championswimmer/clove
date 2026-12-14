//! Claude Code: `<root>/projects/<cwd, non-alphanumerics as ->/<id>.jsonl`,
//! one JSON object per line, each with `cwd`, `gitBranch` and `timestamp`.
//! Subagents log to `<id>/subagents/agent-<aid>.jsonl`, with a
//! `.meta.json` beside it carrying their one-line `description`. Running
//! sessions are recorded in `<root>/sessions/<pid>.json`.

use super::conv::{self, Ev, Item, Reader};
use super::{Ctx, Facts, Live, LogFile, Resume, Scan, SessionSource, parse_time};
use serde::Deserialize;
use serde_json::value::RawValue;
use std::borrow::Cow;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

pub const SOURCE: SessionSource = SessionSource {
    id: "claude",
    bin: "claude",
    root,
    logs,
    scan: Scan::Lines { start, line },
    titles: None,
    conversation: Some(Reader { relevant, parse }),
    transcript: None,
    resume: Some(resume),
    live: Some(live),
    procs: &[],
};

fn root(home: &Path) -> PathBuf {
    std::env::var_os("CLAUDE_CONFIG_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".claude"))
}

fn logs(root: &Path, since: u64) -> Vec<LogFile> {
    let mut out = vec![];
    for project in super::dirs_in(&root.join("projects")) {
        super::files_in(&project, ".jsonl", since, &mut out);
        for session in super::dirs_in(&project) {
            super::files_in(&session.join("subagents"), ".jsonl", since, &mut out);
        }
    }
    out
}

fn start(path: &Path) -> Facts {
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    let parent_dir = path.parent();
    if parent_dir
        .and_then(|p| p.file_name())
        .is_some_and(|n| n == "subagents")
    {
        #[derive(Deserialize)]
        struct Meta {
            description: Option<String>,
            #[serde(rename = "agentType")]
            agent_type: Option<String>,
        }
        let meta: Option<Meta> = std::fs::read(path.with_extension("meta.json"))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok());
        let parent = parent_dir
            .and_then(|p| p.parent())
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().to_string());
        return Facts {
            id: stem,
            parent,
            kind: Some(
                meta.as_ref()
                    .and_then(|m| m.agent_type.clone())
                    .map_or("subagent".into(), |t| format!("subagent:{t}")),
            ),
            description: meta.and_then(|m| m.description).filter(|d| !d.trim().is_empty()),
            ..Default::default()
        };
    }
    Facts {
        id: stem,
        ..Default::default()
    }
}

#[derive(Deserialize)]
struct Line<'a> {
    #[serde(rename = "type", borrow, default)]
    ty: Option<Cow<'a, str>>,
    #[serde(borrow, default)]
    cwd: Option<Cow<'a, str>>,
    #[serde(rename = "gitBranch", borrow, default)]
    branch: Option<Cow<'a, str>>,
    #[serde(borrow, default)]
    timestamp: Option<Cow<'a, str>>,
    #[serde(rename = "aiTitle", default)]
    ai_title: Option<String>,
    #[serde(rename = "customTitle", default)]
    custom_title: Option<String>,
    #[serde(rename = "isMeta", default)]
    is_meta: bool,
    #[serde(rename = "isSidechain", default)]
    sidechain: bool,
    /// Set on every line of a subagent's own log (`subagents/agent-*.jsonl`).
    #[serde(rename = "agentId", borrow, default)]
    agent_id: Option<Cow<'a, str>>,
    #[serde(rename = "isCompactSummary", default)]
    compact: bool,
    #[serde(borrow, default)]
    message: Option<&'a RawValue>,
    #[serde(rename = "toolUseResult", borrow, default)]
    tool_use_result: Option<&'a RawValue>,
}

#[derive(Deserialize)]
struct Msg<'a> {
    #[serde(borrow, default)]
    content: Option<&'a RawValue>,
}

#[derive(Deserialize)]
struct Block<'a> {
    #[serde(rename = "type", borrow, default)]
    ty: Cow<'a, str>,
    #[serde(borrow, default)]
    id: Option<Cow<'a, str>>,
    #[serde(borrow, default)]
    name: Option<Cow<'a, str>>,
    #[serde(borrow, default)]
    input: Option<&'a RawValue>,
    #[serde(borrow, default)]
    tool_use_id: Option<Cow<'a, str>>,
    #[serde(borrow, default)]
    content: Option<&'a RawValue>,
    #[serde(default)]
    text: Option<String>,
    #[serde(default)]
    thinking: Option<String>,
    #[serde(default)]
    is_error: bool,
}

/// A message's content: a string, or blocks.
enum Content<'a> {
    Text(String),
    Blocks(Vec<Block<'a>>),
}

fn content<'a>(message: Option<&'a RawValue>) -> Option<Content<'a>> {
    let m: Msg<'a> = serde_json::from_str(message?.get()).ok()?;
    let c = m.content?;
    if c.get().starts_with('"') {
        return serde_json::from_str(c.get()).ok().map(Content::Text);
    }
    serde_json::from_str(c.get()).ok().map(Content::Blocks)
}

fn line(f: &mut Facts, ctx: &Ctx, raw: &[u8]) {
    let Ok(l) = serde_json::from_slice::<Line>(raw) else {
        return;
    };
    let at = l.timestamp.as_deref().map_or(0, parse_time);
    f.seen(at);
    if let Some(cw) = &l.cwd {
        f.in_dir(cw, l.branch.as_deref());
    }
    match l.ty.as_deref() {
        Some("ai-title") => {
            if let Some(t) = &l.ai_title {
                f.set_title(t, false)
            }
        }
        Some("custom-title") => {
            if let Some(t) = &l.custom_title {
                f.set_title(t, true)
            }
        }
        Some("assistant") => {
            if let Some(Content::Blocks(bs)) = content(l.message) {
                for b in bs.iter().filter(|b| b.ty == "tool_use") {
                    if let (Some(id), Some(input)) = (&b.id, b.input) {
                        f.tool_input(ctx, id, input.get(), at);
                    }
                }
            }
        }
        Some("user") if !l.is_meta && !l.compact => match content(l.message) {
            Some(Content::Text(t)) => {
                if is_prompt(&t) {
                    f.prompt(&clean_prompt(&t));
                }
            }
            Some(Content::Blocks(bs)) => {
                for b in &bs {
                    match (b.ty.as_ref(), &b.tool_use_id, &b.text) {
                        ("tool_result", Some(id), _) => {
                            if let Some(c) = b.content {
                                f.tool_result(ctx, id, c.get())
                            }
                        }
                        ("text", _, Some(t)) if is_prompt(t) => f.prompt(&clean_prompt(t)),
                        _ => {}
                    }
                }
            }
            None => {}
        },
        _ => {}
    }
}

/// Text the user typed, not a command's output or a notice the harness adds.
fn is_prompt(t: &str) -> bool {
    let t = t.trim_start();
    !(t.is_empty()
        || t.starts_with("<local-command")
        || t.starts_with("<command-")
        || t.starts_with("<task-notification")
        || t.starts_with("Caveat:")
        || t.starts_with("[Request interrupted"))
        && !clean_prompt(t).is_empty()
}

/// The prompt without the `<system-reminder>` blocks around it.
fn clean_prompt(t: &str) -> String {
    let mut s = t.to_string();
    while let Some(i) = s.find("<system-reminder>") {
        match s[i..].find("</system-reminder>") {
            Some(j) => s.replace_range(i..i + j + "</system-reminder>".len(), ""),
            None => s.truncate(i),
        }
    }
    s.trim().to_string()
}

/// The folder Claude keys a session's project by: its path with every
/// non-alphanumeric character as `-`.
pub fn project_key(cwd: &str) -> String {
    cwd.chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect()
}

/// `claude --resume <id>`, run in the folder its project is keyed by:
/// Claude finds the session from there only.
fn resume(f: &Facts, log: &Path) -> Option<Resume> {
    let project = log.parent()?;
    let key = project.file_name()?.to_string_lossy().to_string();
    let cwd = f
        .cwd
        .iter()
        .chain(f.cwds.keys())
        .find(|c| project_key(c) == key)
        .or(f.cwd.as_ref())?;
    Some(Resume {
        session: f.id.clone(),
        program: "claude".into(),
        args: vec!["--resume".into(), f.id.clone()],
        cwd: PathBuf::from(cwd),
    })
}

/// `<root>/sessions/<pid>.json`: the session each running Claude holds,
/// and whether it is busy. A pid file left by a crash names a dead pid.
fn live(root: &Path) -> HashMap<String, Live> {
    #[derive(Deserialize)]
    struct Pid {
        pid: i32,
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(default)]
        status: Option<String>,
    }
    let mut out = HashMap::new();
    let Ok(rd) = std::fs::read_dir(root.join("sessions")) else {
        return out;
    };
    for e in rd.flatten() {
        if e.path().extension().is_none_or(|x| x != "json") {
            continue;
        }
        let Some(p) = std::fs::read(e.path())
            .ok()
            .and_then(|b| serde_json::from_slice::<Pid>(&b).ok())
        else {
            continue;
        };
        if super::alive(p.pid) {
            out.insert(
                p.session_id,
                Live {
                    pid: p.pid,
                    status: p.status,
                },
            );
        }
    }
    out
}

// ---- conversation ------------------------------------------------------------

fn relevant(l: &[u8]) -> bool {
    conv::has(l, b"\"type\":\"user\"") || conv::has(l, b"\"type\":\"assistant\"")
}

fn parse(raw: &[u8]) -> Vec<Ev> {
    let Ok(l) = serde_json::from_slice::<Line>(raw) else {
        return vec![];
    };
    // Older logs carry a subagent's turns inline, as sidechain lines: they
    // belong to the subagent. A subagent's own log is all sidechain, but its
    // lines name the agent, so they show.
    if l.sidechain && l.agent_id.is_none() {
        return vec![];
    }
    let at = l.timestamp.as_deref().map_or(0, parse_time);
    let mut out = vec![];
    match (l.ty.as_deref(), content(l.message)) {
        (Some("user"), _) if l.compact => out.push(Ev::Item(Item::Note {
            text: "conversation compacted".into(),
            at,
        })),
        (Some("user"), _) if l.is_meta => {}
        (Some("user"), Some(Content::Text(t))) => out.extend(user_text(&t, at)),
        (Some("user"), Some(Content::Blocks(bs))) => {
            #[derive(Deserialize)]
            struct AgentResult {
                #[serde(rename = "agentId")]
                agent_id: Option<String>,
            }
            let agent = l
                .tool_use_result
                .and_then(|r| serde_json::from_str::<AgentResult>(r.get()).ok())
                .and_then(|r| r.agent_id)
                .map(|a| format!("agent-{a}"));
            for b in bs {
                match b.ty.as_ref() {
                    "tool_result" => out.push(Ev::Result {
                        id: b.tool_use_id.as_deref().unwrap_or_default().to_string(),
                        text: b.content.map(|c| conv::result_text(c.get())).unwrap_or_default(),
                        error: b.is_error,
                        agent: agent.clone(),
                    }),
                    "text" => out.extend(user_text(b.text.as_deref().unwrap_or_default(), at)),
                    "image" => out.push(Ev::Item(Item::Note {
                        text: "image attached".into(),
                        at,
                    })),
                    _ => {}
                }
            }
        }
        (Some("assistant"), Some(Content::Blocks(bs))) => {
            for b in bs {
                match b.ty.as_ref() {
                    "text" => {
                        let t = b.text.unwrap_or_default();
                        if !t.trim().is_empty() {
                            out.push(Ev::Item(Item::Assistant { text: t, at }));
                        }
                    }
                    "thinking" => {
                        let t = b.thinking.unwrap_or_default();
                        if !t.trim().is_empty() {
                            out.push(Ev::Item(Item::Thinking {
                                text: conv::clip(&t, 4000),
                                at,
                            }));
                        }
                    }
                    "tool_use" => {
                        let mut it = conv::tool_item(
                            b.id.as_deref().unwrap_or_default(),
                            b.name.as_deref().unwrap_or("tool"),
                            b.input.map(|i| i.get()).unwrap_or("{}"),
                            at,
                        );
                        if let Item::Tool { cwd, .. } = &mut it
                            && cwd.is_none()
                        {
                            *cwd = l.cwd.as_deref().map(str::to_string);
                        }
                        out.push(Ev::Item(it))
                    }
                    _ => {}
                }
            }
        }
        (Some("assistant"), Some(Content::Text(t))) if !t.trim().is_empty() => {
            out.push(Ev::Item(Item::Assistant { text: t, at }))
        }
        _ => {}
    }
    out
}

/// A user line's text: a prompt, a slash command, or a notice.
fn user_text(t: &str, at: u64) -> Vec<Ev> {
    let s = t.trim_start();
    if let Some(rest) = s.strip_prefix("<command-name>") {
        let name = rest.split("</command-name>").next().unwrap_or_default();
        let args = s
            .split("<command-args>")
            .nth(1)
            .and_then(|a| a.split("</command-args>").next())
            .unwrap_or_default();
        return vec![Ev::Item(Item::Note {
            text: super::one_line(&format!("{name} {args}"), 200),
            at,
        })];
    }
    if s.starts_with("[Request interrupted") {
        return vec![Ev::Item(Item::Note {
            text: "interrupted by the user".into(),
            at,
        })];
    }
    if s.starts_with("<task-notification") {
        return vec![Ev::Item(Item::Note {
            text: "a background task finished".into(),
            at,
        })];
    }
    if !is_prompt(s) {
        return vec![];
    }
    vec![Ev::Item(Item::User {
        text: clean_prompt(s),
        at,
    })]
}
