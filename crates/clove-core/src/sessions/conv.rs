//! A session's conversation, read a page at a time: a log of 100+ MB is
//! indexed once (the byte offset of each line that shows something) and
//! only the lines of the page asked for are parsed.

use super::{Session, source};
use anyhow::{Context, Result};
use serde::Serialize;
use std::collections::HashMap;
use std::io::{BufRead, Seek, SeekFrom};
use std::path::{Path, PathBuf};

/// One thing in a conversation.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case")]
#[allow(clippy::large_enum_variant)] // read a page at a time; boxing buys nothing
pub enum Item {
    User {
        text: String,
        at: u64,
    },
    Assistant {
        text: String,
        at: u64,
    },
    /// The model's reasoning, clipped; UIs keep it folded.
    Thinking {
        text: String,
        at: u64,
    },
    Tool {
        id: String,
        name: String,
        /// One line: the command, file or pattern.
        input: String,
        /// More of the input (pretty JSON or the full command), clipped.
        detail: String,
        /// Its result, clipped; None while it runs (or past the page).
        result: Option<String>,
        result_lines: u32,
        error: bool,
        /// The subagent it started, by session id.
        agent: Option<String>,
        /// How UIs can show it richly, read from the input's shape.
        #[serde(skip_serializing_if = "Option::is_none")]
        view: Option<ToolView>,
        /// The folder it ran in, when the log says (Claude's line `cwd`,
        /// Codex's `workdir`).
        #[serde(skip_serializing_if = "Option::is_none")]
        cwd: Option<String>,
        at: u64,
    },
    /// A slash command, a compaction, an interruption.
    Note {
        text: String,
        at: u64,
    },
}

/// A tool call's input, by shape (any agent's): UIs draw an edit as a
/// diff, a command as a shell line, a todo list as checkboxes.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(tag = "view", rename_all = "snake_case")]
pub enum ToolView {
    /// `old_string` replaced by `new_string` in `path`.
    Edit {
        path: String,
        old: String,
        new: String,
    },
    /// A whole file written.
    Write {
        path: String,
        content: String,
    },
    /// A patch (`apply_patch`, unified diff).
    Patch {
        text: String,
    },
    Shell {
        command: String,
    },
    Todos {
        items: Vec<Todo>,
    },
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Todo {
    pub text: String,
    /// `pending`, `in_progress` or `completed`.
    pub status: String,
}

/// The view a tool input's shape implies.
pub fn tool_view(v: &serde_json::Value) -> Option<ToolView> {
    let s = |k: &str| v.get(k).and_then(|x| x.as_str()).map(|x| clip(x, 20_000));
    if let serde_json::Value::String(code) = v {
        let t = code.trim_start();
        return (t.starts_with("*** Begin Patch") || t.starts_with("--- ") || t.starts_with("diff --git"))
            .then(|| ToolView::Patch {
                text: clip(code, 20_000),
            });
    }
    let path = s("file_path").or_else(|| s("path"));
    if let (Some(path), Some(old), Some(new)) = (&path, s("old_string"), s("new_string")) {
        return Some(ToolView::Edit {
            path: tilde(path),
            old,
            new,
        });
    }
    if let (Some(path), Some(content)) = (&path, s("content")) {
        return Some(ToolView::Write {
            path: tilde(path),
            content,
        });
    }
    if let Some(p) = s("patch").or_else(|| s("input").filter(|i| i.contains("*** Begin Patch"))) {
        return Some(ToolView::Patch { text: p });
    }
    if let Some(todos) = v.get("todos").and_then(|t| t.as_array()) {
        let items = todos
            .iter()
            .filter_map(|t| {
                Some(Todo {
                    text: t
                        .get("content")
                        .or_else(|| t.get("text"))
                        .or_else(|| t.get("step"))?
                        .as_str()?
                        .to_string(),
                    status: t
                        .get("status")
                        .and_then(|x| x.as_str())
                        .unwrap_or("pending")
                        .to_string(),
                })
            })
            .collect();
        return Some(ToolView::Todos { items });
    }
    if let Some(plan) = v.get("plan").and_then(|t| t.as_array()) {
        // Codex's update_plan: [{step, status}].
        return tool_view(&serde_json::json!({ "todos": plan }));
    }
    let cmd = match v.get("command").or_else(|| v.get("cmd")) {
        Some(serde_json::Value::String(c)) => Some(c.clone()),
        Some(serde_json::Value::Array(a)) => {
            Some(a.iter().filter_map(|x| x.as_str()).collect::<Vec<_>>().join(" "))
        }
        _ => None,
    };
    cmd.map(|command| ToolView::Shell {
        command: tilde(&clip(&command, 4000)),
    })
}

/// What a source's line parser finds on one line.
pub enum Ev {
    Item(Item),
    /// The result of an earlier tool call.
    Result {
        id: String,
        text: String,
        error: bool,
        agent: Option<String>,
    },
}

/// A source's conversation parser.
#[derive(Clone, Copy)]
pub struct Reader {
    /// A cheap test: can this line show anything?
    pub relevant: fn(&[u8]) -> bool,
    pub parse: fn(&[u8]) -> Vec<Ev>,
}

/// `needle` in `hay`: a scan for its first byte, then a compare.
pub fn has(hay: &[u8], needle: &[u8]) -> bool {
    let Some((&first, rest)) = needle.split_first() else {
        return true;
    };
    let mut i = 0;
    while let Some(p) = hay[i..].iter().position(|&b| b == first) {
        let at = i + p + 1;
        if hay[at..].starts_with(rest) {
            return true;
        }
        i = at;
    }
    false
}

pub fn clip(s: &str, max: usize) -> String {
    match s.char_indices().nth(max) {
        Some((i, _)) => format!("{}…", &s[..i]),
        None => s.to_string(),
    }
}

/// Text of a tool result: a string, or text blocks.
pub fn result_text(raw: &str) -> String {
    if let Ok(s) = serde_json::from_str::<String>(raw) {
        return s;
    }
    match serde_json::from_str::<serde_json::Value>(raw) {
        Ok(serde_json::Value::Array(a)) => a
            .iter()
            .filter_map(|b| b.get("text").and_then(|t| t.as_str()))
            .collect::<Vec<_>>()
            .join("\n"),
        Ok(v) => v.to_string(),
        Err(_) => raw.to_string(),
    }
}

fn tilde(s: &str) -> String {
    let home = crate::util::home().to_string_lossy().to_string();
    if home.len() > 1 {
        s.replace(&home, "~")
    } else {
        s.to_string()
    }
}

/// A tool call from its name and raw JSON input (or a code string).
pub fn tool_item(id: &str, name: &str, raw_input: &str, at: u64) -> Item {
    let v: serde_json::Value = serde_json::from_str(raw_input).unwrap_or(serde_json::Value::Null);
    let (input, detail) = match &v {
        serde_json::Value::String(code) => (first_line(code), clip(code, 4000)),
        serde_json::Value::Object(o) => {
            let pick = [
                "command",
                "cmd",
                "description",
                "file_path",
                "path",
                "pattern",
                "url",
                "query",
                "skill",
                "prompt",
            ]
            .iter()
            .find_map(|k| {
                o.get(*k)
                    .and_then(|x| x.as_str())
                    .filter(|s| !s.trim().is_empty())
            });
            let short = pick.map(first_line).unwrap_or_else(|| clip(&v.to_string(), 160));
            let full = match o.get("command").or(o.get("cmd")).and_then(|c| c.as_str()) {
                Some(c) if o.len() <= 3 => c.to_string(),
                _ => serde_json::to_string_pretty(&v).unwrap_or_default(),
            };
            (short, clip(&full, 4000))
        }
        _ => (first_line(raw_input), clip(raw_input, 4000)),
    };
    let cwd = ["workdir", "cwd"]
        .iter()
        .find_map(|k| v.get(*k).and_then(|x| x.as_str()))
        .map(str::to_string);
    Item::Tool {
        id: id.to_string(),
        name: name.to_string(),
        input: tilde(&input),
        detail: tilde(&detail),
        result: None,
        result_lines: 0,
        error: false,
        agent: None,
        view: tool_view(&v),
        cwd,
        at,
    }
}

fn first_line(s: &str) -> String {
    let l = s.trim().lines().next().unwrap_or_default();
    clip(l, 200)
}

/// Lines of a tool result after the first this many characters are cut.
const RESULT_CHARS: usize = 3000;
/// Lines past a page read for the results of its last tool calls.
const LOOKAHEAD: usize = 64;

#[derive(Debug, Clone, Serialize)]
pub struct Page {
    pub items: Vec<Item>,
    /// Its first and past-last line, of `total`.
    pub start: usize,
    pub end: usize,
    pub total: usize,
}

/// A conversation's line index: where each line that shows something starts.
pub struct Transcript {
    pub path: PathBuf,
    reader: Reader,
    starts: Vec<u64>,
    /// Bytes indexed (whole lines).
    scanned: u64,
}

impl Transcript {
    /// Indexes the session's log; fails for a source that can't read one.
    pub fn open(s: &Session) -> Result<Self> {
        let src = source(&s.source).context("unknown session source")?;
        let reader = src
            .conversation
            .with_context(|| format!("clove can't read {} conversations yet", src.label()))?;
        Self::with(&super::conversation_log(src, &s.log, &s.id), reader)
    }

    pub fn with(path: &Path, reader: Reader) -> Result<Self> {
        let mut t = Self {
            path: path.to_path_buf(),
            reader,
            starts: vec![],
            scanned: 0,
        };
        t.grow()?;
        Ok(t)
    }

    /// Indexes lines appended since; true when there are new ones.
    pub fn grow(&mut self) -> Result<bool> {
        let f = std::fs::File::open(&self.path).with_context(|| format!("open {}", self.path.display()))?;
        let mut r = std::io::BufReader::with_capacity(1 << 20, f);
        r.seek(SeekFrom::Start(self.scanned))?;
        let before = self.starts.len();
        let mut buf = Vec::with_capacity(1 << 16);
        loop {
            buf.clear();
            let n = r.read_until(b'\n', &mut buf)?;
            if n == 0 || buf.last() != Some(&b'\n') {
                break;
            }
            if (self.reader.relevant)(&buf) {
                self.starts.push(self.scanned);
            }
            self.scanned += n as u64;
        }
        Ok(self.starts.len() > before)
    }

    pub fn len(&self) -> usize {
        self.starts.len()
    }

    pub fn is_empty(&self) -> bool {
        self.starts.is_empty()
    }

    fn read_line(&self, f: &mut std::fs::File, i: usize) -> Result<Vec<u8>> {
        let from = self.starts[i];
        f.seek(SeekFrom::Start(from))?;
        let mut r = std::io::BufReader::new(&mut *f);
        let mut buf = vec![];
        r.read_until(b'\n', &mut buf)?;
        Ok(buf)
    }

    /// The `limit` lines before `end` (the last ones when None), as items,
    /// with the results of their tool calls attached.
    pub fn page(&self, end: Option<usize>, limit: usize) -> Result<Page> {
        let total = self.starts.len();
        let end = end.unwrap_or(total).min(total);
        let start = end.saturating_sub(limit);
        self.range(start, end)
    }

    /// The last `n` items. Counts items, not lines: a line may show nothing
    /// on its own, like a tool result that completes an earlier call.
    pub fn last_items(&self, n: usize) -> Result<Page> {
        let total = self.starts.len();
        let mut back = n.max(1);
        loop {
            let start = total.saturating_sub(back);
            let mut p = self.range(start, total)?;
            if p.items.len() >= n || start == 0 {
                let extra = p.items.len().saturating_sub(n);
                p.items.drain(..extra);
                return Ok(p);
            }
            back = back.saturating_mul(2);
        }
    }

    /// The `limit` lines from `start` on: a live session's tail, read
    /// again from where it began so its calls get their late results.
    pub fn after(&self, start: usize, limit: usize) -> Result<Page> {
        let total = self.starts.len();
        let start = start.min(total);
        self.range(start, start.saturating_add(limit).min(total))
    }

    /// Lines appended since line `from`: indexes them, then reads them.
    /// None when nothing was appended.
    pub fn appended(&mut self, from: usize) -> Result<Option<Page>> {
        self.grow()?;
        let total = self.starts.len();
        if total <= from {
            return Ok(None);
        }
        self.range(from, total).map(Some)
    }

    /// Lines `start..end` as items.
    pub fn range(&self, start: usize, end: usize) -> Result<Page> {
        let total = self.starts.len();
        let mut f = std::fs::File::open(&self.path)?;
        let mut items: Vec<Item> = vec![];
        let mut calls: HashMap<String, usize> = HashMap::new();
        let stop = (end + LOOKAHEAD).min(total);
        for i in start..stop {
            let line = self.read_line(&mut f, i)?;
            for ev in (self.reader.parse)(&line) {
                match ev {
                    Ev::Item(it) if i < end => {
                        if let Item::Tool { id, .. } = &it {
                            calls.insert(id.clone(), items.len());
                        }
                        items.push(it);
                    }
                    Ev::Item(_) => {}
                    Ev::Result {
                        id,
                        text,
                        error: e,
                        agent: a,
                    } => {
                        // No id (agy): the oldest call still waiting.
                        let k = if id.is_empty() {
                            items
                                .iter()
                                .position(|i| matches!(i, Item::Tool { result: None, .. }))
                        } else {
                            calls.get(&id).copied()
                        };
                        if let Some(k) = k
                            && let Some(Item::Tool {
                                result,
                                result_lines,
                                error,
                                agent,
                                ..
                            }) = items.get_mut(k)
                        {
                            *result_lines = text.lines().count() as u32;
                            *result = Some(tilde(&clip(text.trim_end(), RESULT_CHARS)));
                            *error = e;
                            *agent = a;
                        }
                    }
                }
            }
            if i >= end && calls.is_empty() {
                break;
            }
        }
        Ok(Page {
            items,
            start,
            end,
            total,
        })
    }
}

/// The paths among `paths` that name a file or folder under `cwd`, each
/// with where it resolves: relative ones join `cwd`, `~/` expands, a
/// `:line` suffix is dropped. Anything outside `cwd` is left out.
pub fn existing_paths(cwd: &Path, paths: &[String]) -> Vec<(String, PathBuf)> {
    let Ok(base) = cwd.canonicalize() else {
        return vec![];
    };
    let home = crate::util::home();
    paths
        .iter()
        .filter_map(|p| {
            let bare = strip_line(p);
            if bare.is_empty() || bare.len() > 400 {
                return None;
            }
            let full = match bare.strip_prefix("~/") {
                Some(rest) => home.join(rest),
                None => base.join(bare),
            };
            let full = full.canonicalize().ok().filter(|f| f.starts_with(&base))?;
            Some((p.clone(), full))
        })
        .collect()
}

/// `src/a.rs:12:3` -> `src/a.rs`.
fn strip_line(p: &str) -> &str {
    let mut s = p.trim();
    while let Some((head, tail)) = s.rsplit_once(':') {
        if tail.is_empty() || !tail.bytes().all(|b| b.is_ascii_digit()) {
            break;
        }
        s = head;
    }
    s
}

/// Watches one log; dropping it stops the watch.
pub struct LogWatch {
    _w: notify::RecommendedWatcher,
}

/// Calls `on_change` on a background thread once writes to `path` settle
/// for `quiet`. Watches the log's folder (agents may replace the file) and
/// keeps only events naming the log.
pub fn watch_log(
    path: &Path,
    quiet: std::time::Duration,
    on_change: impl Fn() + Send + 'static,
) -> Result<LogWatch> {
    use notify::{EventKind, RecursiveMode, Watcher as _};
    // FSEvents reports real paths (/var/folders is /private/var/folders).
    let path = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    let dir = path.parent().context("log has no folder")?;
    let (tx, rx) = std::sync::mpsc::channel::<notify::Result<notify::Event>>();
    let mut w = notify::recommended_watcher(tx)?;
    w.watch(dir, RecursiveMode::NonRecursive)?;
    let file = path.file_name().map(|f| f.to_owned());
    let hit = move |ev: &notify::Result<notify::Event>| match ev {
        Ok(ev) => {
            !matches!(ev.kind, EventKind::Access(_))
                && ev.paths.iter().any(|p| p.file_name() == file.as_deref())
        }
        Err(_) => false,
    };
    std::thread::spawn(move || {
        // Ends when the watcher (and so the sender) is dropped.
        while let Ok(ev) = rx.recv() {
            if !hit(&ev) {
                continue;
            }
            loop {
                match rx.recv_timeout(quiet) {
                    Ok(_) => continue,
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => break,
                    Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return,
                }
            }
            on_change();
        }
    });
    Ok(LogWatch { _w: w })
}
