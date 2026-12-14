//! Coding-agent sessions linked to the clones they worked in, read from the
//! agents' own logs: which session ran in a clone, made it, or touched it;
//! its conversation; and the command that rejoins it.
//!
//! Every agent with sessions has a [`SessionSource`] in its entry in
//! [`crate::agents::AGENTS`]: where its logs live, a scanner that turns
//! appended log bytes into [`Facts`], a conversation reader and a resume
//! command. Everything else (the index, linking, the CLI and both UIs)
//! reads that table.
//!
//! Read only: clove never writes under an agent's folders. The index lives in
//! clove's state dir (`sessions/index.json`) and only grows by the bytes
//! appended since the last look. Nothing scans in the background: only a UI
//! or `clove sessions` does.

pub(crate) mod agy;
pub(crate) mod claude;
pub(crate) mod codex;
pub mod conv;
pub(crate) mod pi;

use crate::repo::{Clove, state_home};
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::io::{BufRead, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::Instant;

/// One coding agent whose sessions clove reads.
pub struct SessionSource {
    /// Its agent's id in [`crate::agents::AGENTS`].
    pub id: &'static str,
    /// Its command, for "installed" when it has no logs yet.
    pub bin: &'static str,
    /// Where its logs live, from $HOME (its own env override wins).
    pub root: fn(home: &Path) -> PathBuf,
    /// Its log files modified at or after `since` (unix seconds).
    pub logs: fn(root: &Path, since: u64) -> Vec<LogFile>,
    pub scan: Scan,
    /// Titles kept outside the logs, by session id (Codex's index).
    pub titles: Option<TitlesFn>,
    /// Reads a conversation; None: link only.
    pub conversation: Option<conv::Reader>,
    /// Where a session's conversation is when not in its log (agy keeps
    /// one per conversation beside its summaries database).
    pub transcript: Option<fn(log: &Path, id: &str) -> PathBuf>,
    /// The command that rejoins a session; None: it can't.
    pub resume: Option<fn(&Facts, log: &Path) -> Option<Resume>>,
    /// Live sessions by id when the agent records them itself (Claude's pid files).
    pub live: Option<LiveFn>,
    /// Process names whose command line names a live session's id.
    pub procs: &'static [&'static str],
}

/// Titles by session id, from a source's root.
pub type TitlesFn = fn(root: &Path) -> HashMap<String, String>;
/// Live sessions by id, from a source's root.
pub type LiveFn = fn(root: &Path) -> HashMap<String, Live>;

/// How a source's logs turn into facts.
pub enum Scan {
    /// Append-only JSONL, one session per file: `start` reads the path (and
    /// any sidecar), then `line` takes each complete line appended since.
    Lines {
        start: fn(path: &Path) -> Facts,
        line: fn(&mut Facts, &Ctx, &[u8]),
    },
    /// A file re-read whole when it changes, holding many sessions.
    Whole(fn(path: &Path, ctx: &Ctx) -> Vec<Facts>),
}

impl SessionSource {
    pub fn agent(&self) -> &'static crate::agents::Agent {
        crate::agents::agent(self.id).expect("every session source is in AGENTS")
    }

    pub fn label(&self) -> &'static str {
        self.agent().label
    }

    pub fn glyph(&self) -> &'static str {
        self.agent().glyph.unwrap_or("·")
    }

    /// It has logs here, or its command is on PATH.
    pub fn installed(&self, home: &Path) -> bool {
        (self.root)(home).exists() || crate::util::which(self.bin).is_some()
    }
}

/// Every agent clove reads sessions from, in `AGENTS` order.
pub fn sources() -> impl Iterator<Item = &'static SessionSource> {
    crate::agents::AGENTS.iter().filter_map(|a| a.sessions)
}

pub fn source(id: &str) -> Option<&'static SessionSource> {
    sources().find(|s| s.id == id)
}

/// A log file and what `stat` says.
#[derive(Debug, Clone)]
pub struct LogFile {
    pub path: PathBuf,
    pub size: u64,
    pub mtime: u64,
}

/// Lists `dir`'s files whose name ends with `ext`, modified since `since`.
pub(crate) fn files_in(dir: &Path, ext: &str, since: u64, out: &mut Vec<LogFile>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let name = e.file_name();
        if !name.to_string_lossy().ends_with(ext) {
            continue;
        }
        if let Ok(m) = e.metadata()
            && m.is_file()
        {
            let mtime = mtime_of(&m);
            if mtime >= since {
                out.push(LogFile {
                    path: e.path(),
                    size: m.len(),
                    mtime,
                });
            }
        }
    }
}

pub(crate) fn mtime_of(m: &std::fs::Metadata) -> u64 {
    m.modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_secs())
}

pub(crate) fn dirs_in(dir: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(dir)
        .map(|rd| {
            rd.flatten()
                .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
                .map(|e| e.path())
                .collect()
        })
        .unwrap_or_default()
}

// ---- facts -----------------------------------------------------------------

/// What one session's log says, as far as it has been read.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Facts {
    pub id: String,
    /// The session that spawned it (a subagent).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    /// `subagent`; None: a session of its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// A title the user gave it (wins over generated ones).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub custom_title: bool,
    /// What a subagent was asked to do, in a line.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first_prompt: Option<String>,
    /// Where it started: resuming runs there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
    #[serde(default)]
    pub first_at: u64,
    #[serde(default)]
    pub last_at: u64,
    /// Prompts the user typed.
    #[serde(default)]
    pub prompts: u32,
    /// Lines logged per working directory.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub cwds: BTreeMap<String, u32>,
    /// Lines per `cwd\tbranch`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub branches: BTreeMap<String, u32>,
    /// Tool calls naming a clone folder, by that folder.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub mentions: BTreeMap<String, u32>,
    /// `clove new`/`fork` it ran.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub made: Vec<Made>,
    /// The same, waiting for their tool's result, by tool call id.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pending: Vec<(String, Made)>,
}

/// A `clove new` (or `add`, `fork`) a session ran.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Made {
    pub at: u64,
    /// The clone folder its output printed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// The clone name its arguments imply.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

/// Where clones live, to find them named in tool calls.
pub struct Ctx {
    /// Clone roots as absolute paths and as `~/...`.
    pub roots: Vec<(String, String)>,
}

impl Ctx {
    pub fn new(roots: &[PathBuf], home: &Path) -> Self {
        let home = home.to_string_lossy().to_string();
        let roots = roots
            .iter()
            .map(|r| {
                let abs = r.to_string_lossy().trim_end_matches('/').to_string();
                let tilde = match abs.strip_prefix(&home) {
                    Some(rest) if !home.is_empty() && home != "/" => format!("~{rest}"),
                    _ => abs.clone(),
                };
                (abs, tilde)
            })
            .collect();
        Self { roots }
    }

    /// Clone folders (`<root>/<name>`) named in `text`, each once per call.
    pub fn clone_dirs(&self, text: &str) -> Vec<String> {
        let mut out: Vec<String> = vec![];
        for (abs, tilde) in &self.roots {
            for form in [abs, tilde] {
                let pat = format!("{form}/");
                let mut from = 0;
                while let Some(i) = text[from..].find(&pat) {
                    let start = from + i + pat.len();
                    let name: String = text[start..]
                        .chars()
                        .take_while(|c| c.is_ascii_alphanumeric() || "._-".contains(*c))
                        .collect();
                    from = start;
                    if !name.is_empty() && !name.starts_with('.') {
                        let dir = format!("{abs}/{name}");
                        if !out.contains(&dir) {
                            out.push(dir);
                        }
                    }
                }
                if abs == tilde {
                    break;
                }
            }
        }
        out
    }
}

impl Facts {
    pub fn seen(&mut self, at: u64) {
        if at == 0 {
            return;
        }
        if self.first_at == 0 || at < self.first_at {
            self.first_at = at;
        }
        self.last_at = self.last_at.max(at);
    }

    pub fn in_dir(&mut self, cwd: &str, branch: Option<&str>) {
        if cwd.is_empty() {
            return;
        }
        if self.cwd.is_none() {
            self.cwd = Some(cwd.to_string());
        }
        *self.cwds.entry(cwd.to_string()).or_default() += 1;
        if let Some(b) = branch.filter(|b| !b.is_empty() && *b != "HEAD") {
            *self.branches.entry(format!("{cwd}\t{b}")).or_default() += 1;
        }
    }

    /// A prompt the user typed (not tool output or the agent's own context).
    pub fn prompt(&mut self, text: &str) {
        let t = text.trim();
        if t.is_empty() {
            return;
        }
        self.prompts += 1;
        if self.first_prompt.is_none() {
            self.first_prompt = Some(one_line(t, 160));
        }
    }

    pub fn set_title(&mut self, t: &str, custom: bool) {
        let t = t.trim();
        if t.is_empty() || (self.custom_title && !custom) {
            return;
        }
        self.title = Some(one_line(t, 160));
        self.custom_title |= custom;
    }

    /// A tool call's raw input: clone folders it names, and a `clove new`
    /// or `fork` it runs, which waits for the call's result.
    pub fn tool_input(&mut self, ctx: &Ctx, call: &str, raw: &str, at: u64) {
        for d in ctx.clone_dirs(raw) {
            *self.mentions.entry(d).or_default() += 1;
        }
        // Only a shell command counts: an edit whose text says `clove new` doesn't.
        let names = command_of(raw).map(|c| clove_new_names(&c)).unwrap_or_default();
        for name in names {
            self.pending.push((
                call.to_string(),
                Made {
                    at,
                    path: None,
                    name: Some(name),
                },
            ));
        }
    }

    /// A tool result: completes the `clove new` it answers with the folder it printed.
    pub fn tool_result(&mut self, ctx: &Ctx, call: &str, raw: &str) {
        if !self.pending.iter().any(|(c, _)| c == call) {
            return;
        }
        let dirs = ctx.clone_dirs(raw);
        let (done, rest): (Vec<_>, Vec<_>) = std::mem::take(&mut self.pending)
            .into_iter()
            .partition(|(c, _)| c == call);
        self.pending = rest;
        for (_, mut m) in done {
            m.path = m
                .name
                .as_deref()
                .and_then(|n| dirs.iter().find(|d| d.ends_with(&format!("/{n}"))))
                .cloned();
            self.made.push(m);
        }
    }
}

/// The shell command in a tool call's input: its `command` or `cmd`, or
/// the input itself when it is code (Codex's exec).
pub fn command_of(raw: &str) -> Option<String> {
    match serde_json::from_str::<serde_json::Value>(raw).ok()? {
        serde_json::Value::String(s) => Some(s),
        serde_json::Value::Object(o) => o
            .get("command")
            .or_else(|| o.get("cmd"))
            .and_then(|c| c.as_str())
            .map(str::to_string),
        _ => None,
    }
}

/// The clone names a command line with `clove new|add|fork` would make.
pub fn clove_new_names(raw: &str) -> Vec<String> {
    let mut out = vec![];
    // A JSON-escaped command: newlines and quotes come escaped.
    let text = raw.replace("\\n", "\n").replace("\\\"", "\"");
    for line in text.split(['\n', ';', '&', '|']) {
        let words: Vec<&str> = line.split_whitespace().collect();
        let Some(i) = words.windows(2).position(|w| {
            w[0].trim_matches(['"', '\'', '(', '`']).ends_with("clove")
                && matches!(w[1], "new" | "add" | "fork")
        }) else {
            continue;
        };
        let fork = words[i + 1] == "fork";
        let mut pos: Vec<String> = vec![];
        let mut name = None;
        let mut it = words[i + 2..].iter();
        while let Some(w) = it.next() {
            let w = w.trim_matches(['"', '\'', '`', ')', '\\', ',']);
            match w {
                "-n" | "--name" => name = it.next().map(|s| s.trim_matches(['"', '\'']).to_string()),
                "-b" | "--base" | "-C" | "-x" | "--exec" => {
                    it.next();
                    if w == "-x" || w == "--exec" {
                        break;
                    }
                }
                "--" => break,
                _ if w.starts_with('-') || w.is_empty() => {}
                _ if w.starts_with('$') || w.contains('<') => {}
                _ => pos.push(w.to_string()),
            }
        }
        if fork {
            out.extend(pos.into_iter().skip(1).map(|n| crate::repo::sanitize_name(&n)));
        } else if let Some(n) = name.or_else(|| pos.first().cloned())
            && !n.starts_with("pr:")
        {
            out.push(crate::repo::sanitize_name(&n));
        }
    }
    out.retain(|n| !n.is_empty());
    out
}

pub fn one_line(s: &str, max: usize) -> String {
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    match s.char_indices().nth(max) {
        Some((i, _)) => format!("{}…", &s[..i]),
        None => s,
    }
}

/// Unix seconds from `2026-11-28T18:44:00.123Z` or `2026-11-22 15:40:34+00:00` (UTC).
pub fn parse_time(s: &str) -> u64 {
    let b = s.as_bytes();
    if b.len() < 19 {
        return 0;
    }
    let num = |r: std::ops::Range<usize>| s.get(r).and_then(|x| x.parse::<i64>().ok());
    let (Some(y), Some(mo), Some(d), Some(h), Some(mi), Some(se)) = (
        num(0..4),
        num(5..7),
        num(8..10),
        num(11..13),
        num(14..16),
        num(17..19),
    ) else {
        return 0;
    };
    if y < 1971 {
        return 0;
    }
    // Days from civil (Howard Hinnant).
    let y2 = if mo <= 2 { y - 1 } else { y };
    let era = y2.div_euclid(400);
    let yoe = y2 - era * 400;
    let mp = (mo + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    (days * 86_400 + h * 3600 + mi * 60 + se).max(0) as u64
}

// ---- the index ---------------------------------------------------------------

const INDEX_VERSION: u32 = 1;

/// What clove knows of every log file, so a refresh only reads appended bytes.
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Index {
    pub version: u32,
    /// The clone roots mentions were looked for under; another set rescans.
    pub roots: Vec<String>,
    pub files: BTreeMap<String, Entry>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Entry {
    pub source: String,
    pub size: u64,
    pub mtime: u64,
    /// Bytes read: up to the last complete line.
    pub offset: u64,
    pub sessions: Vec<Facts>,
}

/// Where to look and what for.
pub struct Env {
    pub home: PathBuf,
    /// Holds `index.json`.
    pub state: PathBuf,
    /// Logs untouched for longer are skipped.
    pub days: u64,
    /// Clone roots of every repo clove manages.
    pub roots: Vec<PathBuf>,
    pub sources: Vec<&'static SessionSource>,
}

impl Env {
    /// This user's: every repo's clone root, every source, the last
    /// `CLOVE_SESSIONS_DAYS` days (30).
    pub fn user() -> Self {
        let mut roots: Vec<PathBuf> = crate::repo::known_repos()
            .iter()
            .filter_map(|r| Clove::open(&r.root).ok().map(|c| c.clone_root()))
            .collect();
        roots.sort();
        roots.dedup();
        Self {
            home: crate::util::home(),
            state: state_home().join("sessions"),
            days: std::env::var("CLOVE_SESSIONS_DAYS")
                .ok()
                .and_then(|d| d.parse().ok())
                .unwrap_or(30),
            roots,
            sources: sources().collect(),
        }
    }

    fn index_path(&self) -> PathBuf {
        self.state.join("index.json")
    }
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Refreshed {
    pub files: usize,
    /// Files read (new or grown).
    pub read: usize,
    pub bytes: u64,
    pub ms: f64,
    /// No usable index before.
    pub cold: bool,
    pub index_bytes: u64,
}

impl Index {
    /// The saved index, brought up to date: new files read, grown ones from
    /// where they stopped, gone or old ones dropped. Saved when it changed.
    pub fn refresh(env: &Env) -> Result<(Self, Refreshed)> {
        Self::refresh_with(env, 12)
    }

    /// [`Index::refresh`] reading new logs on at most `threads` threads.
    pub fn refresh_with(env: &Env, threads: usize) -> Result<(Self, Refreshed)> {
        let t = Instant::now();
        let roots: Vec<String> = env
            .roots
            .iter()
            .map(|r| r.to_string_lossy().to_string())
            .collect();
        let saved: Option<Index> = std::fs::read(env.index_path())
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok());
        let mut idx = match saved {
            Some(i) if i.version == INDEX_VERSION && i.roots == roots => i,
            _ => Index {
                version: INDEX_VERSION,
                roots,
                files: BTreeMap::new(),
            },
        };
        let cold = idx.files.is_empty();
        let since = crate::util::now_unix().saturating_sub(env.days * 86_400);
        let ctx = Ctx::new(&env.roots, &env.home);

        let mut work: Vec<(&'static SessionSource, LogFile, Option<Entry>)> = vec![];
        let mut seen = std::collections::HashSet::new();
        let mut total = 0;
        for s in &env.sources {
            for f in (s.logs)(&(s.root)(&env.home), since) {
                total += 1;
                let key = f.path.to_string_lossy().to_string();
                seen.insert(key.clone());
                let old = idx.files.get(&key);
                let fresh = old.is_some_and(|e| e.size == f.size && e.mtime == f.mtime && e.source == s.id);
                if !fresh {
                    work.push((s, f, old.cloned()));
                }
            }
        }
        let before = idx.files.len();
        idx.files.retain(|k, _| seen.contains(k));
        let dropped = before != idx.files.len();

        let bytes = std::sync::atomic::AtomicU64::new(0);
        let next = std::sync::atomic::AtomicUsize::new(0);
        let threads = std::thread::available_parallelism()
            .map_or(4, |n| n.get())
            .min(threads.max(1));
        let results: Vec<(String, Entry)> = std::thread::scope(|sc| {
            let hs: Vec<_> = (0..threads.min(work.len().max(1)))
                .map(|_| {
                    sc.spawn(|| {
                        let mut out = vec![];
                        loop {
                            let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                            let Some((s, f, old)) = work.get(i) else { break };
                            if let Some((e, n)) = scan_file(s, f, old.clone(), &ctx) {
                                bytes.fetch_add(n, std::sync::atomic::Ordering::Relaxed);
                                out.push((f.path.to_string_lossy().to_string(), e));
                            }
                        }
                        out
                    })
                })
                .collect();
            hs.into_iter()
                .flat_map(|h| h.join().unwrap_or_default())
                .collect()
        });
        let read = results.len();
        for (k, e) in results {
            idx.files.insert(k, e);
        }
        let mut index_bytes = std::fs::metadata(env.index_path()).map_or(0, |m| m.len());
        if read > 0 || dropped || cold {
            let data = serde_json::to_vec(&idx)?;
            index_bytes = data.len() as u64;
            std::fs::create_dir_all(&env.state)?;
            crate::util::write_atomic(&env.index_path(), &data)?;
        }
        Ok((
            idx,
            Refreshed {
                files: total,
                read,
                bytes: bytes.into_inner(),
                ms: t.elapsed().as_secs_f64() * 1000.0,
                cold,
                index_bytes,
            },
        ))
    }

    /// Every session with its source and log.
    pub fn sessions(&self) -> impl Iterator<Item = (&'static SessionSource, &Path, &Facts)> {
        self.files.iter().flat_map(|(path, e)| {
            let s = source(&e.source);
            e.sessions
                .iter()
                .filter_map(move |f| s.map(|s| (s, Path::new(path.as_str()), f)))
        })
    }
}

/// Reads what `f` gained since `old` (all of it when shrunk or new).
fn scan_file(s: &SessionSource, f: &LogFile, old: Option<Entry>, ctx: &Ctx) -> Option<(Entry, u64)> {
    match &s.scan {
        Scan::Whole(read) => Some((
            Entry {
                source: s.id.into(),
                size: f.size,
                mtime: f.mtime,
                offset: f.size,
                sessions: read(&f.path, ctx),
            },
            f.size,
        )),
        Scan::Lines { start, line } => {
            let (mut facts, offset) = match old {
                Some(e) if e.offset <= f.size && e.source == s.id && e.sessions.len() == 1 => {
                    (e.sessions.into_iter().next().unwrap_or_default(), e.offset)
                }
                _ => (start(&f.path), 0),
            };
            let file = std::fs::File::open(&f.path).ok()?;
            let mut r = std::io::BufReader::with_capacity(256 * 1024, file);
            r.seek(SeekFrom::Start(offset)).ok()?;
            let mut pos = offset;
            let mut buf = Vec::with_capacity(64 * 1024);
            loop {
                buf.clear();
                let n = r.read_until(b'\n', &mut buf).ok()?;
                // A partial last line is still being written: read it next time.
                if n == 0 || buf.last() != Some(&b'\n') {
                    break;
                }
                pos += n as u64;
                line(&mut facts, ctx, &buf);
            }
            Some((
                Entry {
                    source: s.id.into(),
                    size: f.size,
                    mtime: f.mtime,
                    offset: pos,
                    sessions: vec![facts],
                },
                pos - offset,
            ))
        }
    }
}

// ---- linking ---------------------------------------------------------------

/// How sure the link between a session and a clone is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Strength {
    /// It named the clone's folder in 3+ tool calls (coordinators touch many).
    Weak,
    /// It ran in the main checkout on the clone's branch.
    Medium,
    /// It ran inside the clone.
    Strong,
    /// It made the clone (`clove new`, `fork`).
    Made,
}

impl Strength {
    pub fn label(self) -> &'static str {
        match self {
            Strength::Made => "made",
            Strength::Strong => "worked",
            Strength::Medium => "branch",
            Strength::Weak => "touched",
        }
    }
}

/// A clone as linking sees it: today's name and folder, and past ones.
#[derive(Debug, Clone)]
pub struct CloneRef {
    pub name: String,
    pub branch: Option<String>,
    /// The clone's folder (`<clone root>/<name>`).
    pub dir: PathBuf,
    pub created_at: u64,
    /// Names, folders and branches before a rename.
    pub past: Vec<crate::repo::PastName>,
}

/// A session, with what the UIs show of it.
#[derive(Debug, Clone, Serialize)]
pub struct Session {
    pub source: String,
    pub source_label: String,
    pub id: String,
    pub kind: Option<String>,
    pub parent: Option<String>,
    /// Its title, else what it was asked first.
    pub title: String,
    /// What a subagent was asked to do.
    pub description: Option<String>,
    /// The parent session's title (a subagent).
    pub parent_title: Option<String>,
    pub cwd: Option<PathBuf>,
    pub log: PathBuf,
    pub first_at: u64,
    pub last_at: u64,
    pub prompts: u32,
    pub can_read: bool,
    pub can_resume: bool,
    /// Running now; filled by [`mark_live`].
    pub live: Option<Live>,
}

/// A session linked to a clone, and why.
#[derive(Debug, Clone, Serialize)]
pub struct Link {
    #[serde(flatten)]
    pub session: Session,
    pub strength: Strength,
    pub why: String,
}

/// Sessions linked to each clone, strongest and latest first.
pub type Links = BTreeMap<String, Vec<Link>>;

fn session_of(idx: &Index, s: &'static SessionSource, log: &Path, f: &Facts, titles: &TitleMap) -> Session {
    let title_of = |f: &Facts| {
        f.title
            .clone()
            .or_else(|| titles.get(&(s.id, f.id.clone())).cloned())
    };
    let parent_title = f.parent.as_ref().and_then(|p| {
        idx.sessions()
            .find(|(ps, _, pf)| ps.id == s.id && &pf.id == p)
            .and_then(|(_, _, pf)| title_of(pf).or_else(|| pf.first_prompt.clone()))
    });
    let title = f
        .description
        .clone()
        .or_else(|| title_of(f))
        .or_else(|| f.first_prompt.clone())
        .unwrap_or_else(|| "untitled".into());
    Session {
        source: s.id.into(),
        source_label: s.label().into(),
        id: f.id.clone(),
        kind: f.kind.clone(),
        parent: f.parent.clone(),
        title,
        description: f.description.clone(),
        parent_title,
        cwd: f.cwd.as_ref().map(PathBuf::from),
        log: log.to_path_buf(),
        first_at: f.first_at,
        last_at: f.last_at,
        prompts: f.prompts,
        can_read: s.conversation.is_some() && conversation_log(s, log, &f.id).is_file(),
        can_resume: s.resume.is_some(),
        live: None,
    }
}

/// The file holding a session's conversation.
pub fn conversation_log(s: &SessionSource, log: &Path, id: &str) -> PathBuf {
    s.transcript.map_or_else(|| log.to_path_buf(), |t| t(log, id))
}

type TitleMap = HashMap<(&'static str, String), String>;

fn titles(env: &Env) -> TitleMap {
    let mut m = HashMap::new();
    for s in &env.sources {
        if let Some(t) = s.titles {
            for (id, title) in t(&(s.root)(&env.home)) {
                m.insert((s.id, id), title);
            }
        }
    }
    m
}

fn under(path: &str, dir: &str) -> bool {
    path == dir || path.strip_prefix(dir).is_some_and(|r| r.starts_with('/'))
}

/// How `f` relates to clone `c` of the repo at `root`, if at all.
pub fn link_one(f: &Facts, root: &Path, c: &CloneRef) -> Option<(Strength, String)> {
    let root = root.to_string_lossy();
    let mut dirs: Vec<(String, Option<&str>)> = vec![(c.dir.to_string_lossy().to_string(), None)];
    for p in &c.past {
        dirs.push((p.dir.to_string_lossy().to_string(), Some(p.name.as_str())));
    }
    let as_old = |old: Option<&str>| old.map(|o| format!(" (as {o})")).unwrap_or_default();
    // Made it: the folder `clove new` printed, else the name it was given
    // within 15 minutes of the clone's birth.
    for m in f.made.iter().chain(f.pending.iter().map(|(_, m)| m)) {
        if let Some(p) = &m.path
            && let Some((_, old)) = dirs.iter().find(|(d, _)| d == p)
        {
            return Some((Strength::Made, format!("ran clove new{}", as_old(*old))));
        }
        let near = m.at.abs_diff(c.created_at) <= 900;
        let named = m.name.as_deref().is_some_and(|n| {
            n == c.name
                || c.past.iter().any(|p| p.name == n)
                || c.branch
                    .as_deref()
                    .is_some_and(|b| crate::repo::sanitize_name(b) == n)
        });
        if m.path.is_none() && near && named {
            return Some((Strength::Made, "ran clove new as it was made".into()));
        }
    }
    for (d, old) in &dirs {
        let n: u32 = f.cwds.iter().filter(|(cw, _)| under(cw, d)).map(|(_, n)| n).sum();
        if n > 0 {
            return Some((Strength::Strong, format!("ran in it{} ({n} lines)", as_old(*old))));
        }
    }
    let mut branches: Vec<&str> = c.branch.iter().map(String::as_str).collect();
    branches.extend(c.past.iter().filter_map(|p| p.branch.as_deref()));
    if !branches.is_empty() {
        let n: u32 = f
            .branches
            .iter()
            .filter(|(k, _)| {
                k.split_once('\t')
                    .is_some_and(|(cw, b)| under(cw, &root) && branches.contains(&b))
            })
            .map(|(_, n)| n)
            .sum();
        if n > 0 {
            return Some((
                Strength::Medium,
                format!("main checkout on its branch ({n} lines)"),
            ));
        }
    }
    let n: u32 = dirs.iter().filter_map(|(d, _)| f.mentions.get(d)).sum();
    if n >= 3 {
        return Some((Strength::Weak, format!("{n} tool calls name it")));
    }
    None
}

/// Every session linked to each of `clones` (repo at `root`).
pub fn link(idx: &Index, env: &Env, root: &Path, clones: &[CloneRef]) -> Links {
    let titles = titles(env);
    let mut out: Links = clones.iter().map(|c| (c.name.clone(), vec![])).collect();
    for (s, log, f) in idx.sessions() {
        for c in clones {
            if let Some((strength, why)) = link_one(f, root, c) {
                out.entry(c.name.clone()).or_default().push(Link {
                    session: session_of(idx, s, log, f, &titles),
                    strength,
                    why,
                });
            }
        }
    }
    for v in out.values_mut() {
        v.sort_by(|a, b| {
            b.strength
                .cmp(&a.strength)
                .then(b.session.last_at.cmp(&a.session.last_at))
        });
    }
    out
}

/// What a clone is for, from its links: the strongest (worked in or made)
/// subagent's description, else the strongest session's title. Weak links
/// alone don't name it.
pub fn best_title(links: &[Link]) -> Option<&Link> {
    let top = links.iter().map(|l| l.strength).max()?;
    if top < Strength::Medium {
        return None;
    }
    let best: Vec<&Link> = links
        .iter()
        .filter(|l| l.strength >= Strength::Strong.min(top))
        .collect();
    best.iter()
        .filter(|l| l.session.description.is_some())
        .max_by_key(|l| (l.strength, l.session.last_at))
        .or_else(|| best.iter().max_by_key(|l| (l.strength, l.session.last_at)))
        .copied()
}

/// Finds a session by id or unique id prefix (at least 4 characters).
pub fn find(idx: &Index, env: &Env, id: &str) -> Result<(Session, Facts)> {
    let titles = titles(env);
    let id = id.trim();
    let exact: Vec<_> = idx.sessions().filter(|(_, _, f)| f.id == id).collect();
    let hits = if exact.is_empty() && id.len() >= 4 {
        idx.sessions()
            .filter(|(_, _, f)| {
                f.id.starts_with(id) || f.id.strip_prefix("agent-").is_some_and(|x| x.starts_with(id))
            })
            .collect()
    } else {
        exact
    };
    match hits.as_slice() {
        [] => bail!("no session `{id}` in the last {} days of agent logs", env.days),
        [(s, log, f)] => Ok((session_of(idx, s, log, f, &titles), (*f).clone())),
        many => bail!("`{id}` matches {} sessions; give more of the id", many.len()),
    }
}

impl Clove {
    /// This repo's clones as linking sees them.
    pub fn clone_refs(&self) -> Result<Vec<CloneRef>> {
        let mut out = vec![];
        for n in self.clone_names()? {
            if let Some(m) = self.clone_meta(&n)? {
                out.push(CloneRef {
                    dir: m.mount.clone(),
                    name: n,
                    branch: m.branch,
                    created_at: m.created_at,
                    past: m.past,
                });
            }
        }
        Ok(out)
    }

    /// Sessions linked to each clone, the index refreshed first, live ones marked.
    pub fn sessions(&self) -> Result<(Links, Refreshed)> {
        let env = Env::user();
        let (idx, r) = Index::refresh(&env)?;
        let mut links = link(&idx, &env, &self.root, &self.clone_refs()?);
        let live = live_sessions(&env);
        for l in links.values_mut().flatten() {
            mark_live(&mut l.session, &live);
        }
        Ok((links, r))
    }
}

// ---- live sessions and resuming -----------------------------------------

/// A running agent process holding a session.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Live {
    pub pid: i32,
    /// What the agent says it is doing (`busy`, `idle`), when it says.
    pub status: Option<String>,
}

pub(crate) fn alive(pid: i32) -> bool {
    pid > 0
        && (unsafe { libc::kill(pid, 0) } == 0
            || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM))
}

/// Live sessions of every source, by (source, id): what the agents record,
/// then ids found in the command lines of their processes.
pub fn live_sessions(env: &Env) -> HashMap<(String, String), Live> {
    let mut out = HashMap::new();
    for s in &env.sources {
        if let Some(f) = s.live {
            for (id, l) in f(&(s.root)(&env.home)) {
                out.insert((s.id.to_string(), id), l);
            }
        }
    }
    let wanted: Vec<&SessionSource> = env
        .sources
        .iter()
        .copied()
        .filter(|s| !s.procs.is_empty())
        .collect();
    if wanted.is_empty() {
        return out;
    }
    for (pid, _, exe) in crate::backend::processes() {
        let name = exe
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        for s in &wanted {
            if !s.procs.contains(&name.as_str()) {
                continue;
            }
            let Some(args) = crate::backend::proc_args(pid) else {
                continue;
            };
            for a in args.iter().skip(1) {
                if a.len() >= 8 && a.chars().all(|c| c.is_ascii_hexdigit() || c == '-') {
                    out.entry((s.id.to_string(), a.clone()))
                        .or_insert(Live { pid, status: None });
                }
            }
        }
    }
    out
}

/// Marks a session live when it runs; a subagent when its parent runs and
/// it logged in the last 5 minutes (a finished one stays quiet).
pub fn mark_live(s: &mut Session, live: &HashMap<(String, String), Live>) {
    let fresh = crate::util::now_unix().saturating_sub(s.last_at) < 300;
    s.live = match &s.parent {
        Some(p) if fresh => live.get(&(s.source.clone(), p.clone())).cloned(),
        Some(_) => None,
        None => live.get(&(s.source.clone(), s.id.clone())).cloned(),
    };
}

/// The running process holding the session a resume would rejoin, if any.
pub fn running(source: &str, resume: &Resume) -> Option<Live> {
    live_sessions(&Env::user()).remove(&(source.to_string(), resume.session.clone()))
}

/// The command that rejoins a session, and where it runs.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Resume {
    /// The session it rejoins (a subagent's parent).
    pub session: String,
    pub program: String,
    pub args: Vec<String>,
    pub cwd: PathBuf,
}

impl Resume {
    /// `cd '<cwd>' && claude --resume <id>`, for people and shells.
    pub fn shell(&self) -> String {
        let q = |s: &str| {
            if s.chars()
                .all(|c| c.is_ascii_alphanumeric() || "-_./:@=".contains(c))
            {
                s.to_string()
            } else {
                format!("'{}'", s.replace('\'', r"'\''"))
            }
        };
        let mut v = vec![q(&self.program)];
        v.extend(self.args.iter().map(|a| q(a)));
        format!("cd {} && {}", q(&self.cwd.to_string_lossy()), v.join(" "))
    }
}

/// How to rejoin a session (a subagent: its parent): refused when its
/// source can't, or the folder it ran in is gone.
pub fn resume_plan(idx: &Index, session: &Session, facts: &Facts) -> Result<Resume> {
    let s = source(&session.source).context("unknown session source")?;
    let build = s
        .resume
        .with_context(|| format!("{} sessions can't be resumed from clove", s.label()))?;
    let parent = facts.parent.as_ref().and_then(|p| {
        idx.sessions()
            .find(|(ps, _, pf)| ps.id == s.id && &pf.id == p)
            .map(|(_, log, pf)| (log.to_path_buf(), pf.clone()))
    });
    let (log, facts) = parent.unwrap_or_else(|| (session.log.clone(), facts.clone()));
    build(&facts, &log).with_context(|| format!("no folder recorded for session {}", session.id))
}

impl Resume {
    /// Before running it: mounts the clone it runs in when unmounted, and
    /// refuses when the folder is gone (the agent would not find the session).
    pub fn ready(&self) -> Result<()> {
        if !self.cwd.is_dir() {
            let cwd = self.cwd.to_string_lossy();
            for r in crate::repo::known_repos() {
                let Ok(c) = Clove::open(&r.root) else { continue };
                for cr in c.clone_refs().unwrap_or_default() {
                    if under(&cwd, &cr.dir.to_string_lossy()) {
                        c.mount(&cr.name)?;
                    }
                }
            }
        }
        if !self.cwd.is_dir() {
            bail!(
                "{} is gone; the session can only be resumed from the folder it ran in",
                self.cwd.display()
            );
        }
        Ok(())
    }

    /// The agent, in the session's folder (stdio left to the caller).
    pub fn command(&self) -> std::process::Command {
        let mut c = std::process::Command::new(&self.program);
        c.args(&self.args).current_dir(&self.cwd);
        c
    }
}

/// A session by id or prefix, the index refreshed and its liveness marked.
pub fn lookup(id: &str) -> Result<(Index, Session, Facts)> {
    let env = Env::user();
    let (idx, _) = Index::refresh(&env)?;
    let (mut s, f) = find(&idx, &env, id)?;
    mark_live(&mut s, &live_sessions(&env));
    Ok((idx, s, f))
}

#[cfg(test)]
mod tests;
