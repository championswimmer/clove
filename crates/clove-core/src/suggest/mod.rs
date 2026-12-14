//! Setup suggestions learned from the agent sessions that ran in a repo's
//! clones: commands agents ran to get a fresh clone working (installs,
//! builds, codegen) that the golden image could have run once instead.
//!
//! Local and deterministic. A command counts when it ran early in a
//! clone's life (before the agent's first edit there, within its first
//! [`EARLY_COMMANDS`] commands), or right after an error that says
//! something was missing ([`classify::missing_artifact`]). One clone is
//! chance; [`MIN_CLONES`] make a suggestion. Only command lines and short
//! error lines leave the transcripts.

pub mod classify;
pub mod shell;

use crate::config::{FileConfig, Step};
use crate::repo::Clove;
use crate::sessions::conv::{self, Ev, Item, ToolView};
use crate::sessions::{self, Facts};
use anyhow::{Context, Result, bail};
use classify::{Kind, Setup};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::{BufRead, Seek, SeekFrom};
use std::path::{Path, PathBuf};

/// A clone's first commands, before any edit, are the ones that set it up.
pub const EARLY_COMMANDS: u32 = 10;
/// A setup command within this many commands of a missing-artifact error
/// (in the same clone) fixed it. Agents read around first: a few greps
/// and cats come between.
pub const FIX_WINDOW: u32 = 15;
/// Distinct clones a command must show up in.
pub const MIN_CLONES: usize = 2;

/// One setup command an agent ran in a clone, and why it counts.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Obs {
    pub clone: String,
    pub source: String,
    pub session: String,
    /// Where it ran, relative to the clone's worktree ("" for its root).
    pub dir: String,
    pub command: String,
    pub key: String,
    pub family: String,
    pub kind: Kind,
    pub at: u64,
    /// Before the agent's first edit in the clone, among its first commands.
    pub early: bool,
    /// The missing-artifact line it followed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// The command that failed passed after it.
    #[serde(default)]
    pub confirmed: bool,
}

/// Where a repo's clones live, to tell which commands ran in one.
#[derive(Debug, Clone)]
pub struct Place {
    /// `<repo>.clove`, absolute, no trailing slash.
    pub clone_root: String,
    /// The repo's name: a clone's worktree is `<clone root>/<clone>/<repo>`.
    pub repo: String,
    pub home: String,
}

impl Place {
    pub fn of(c: &Clove) -> Self {
        Self {
            clone_root: c.clone_root().to_string_lossy().trim_end_matches('/').to_string(),
            repo: c.name.clone(),
            home: crate::util::home().to_string_lossy().to_string(),
        }
    }

    /// The clone and the folder inside its worktree that `dir` is.
    pub fn locate(&self, dir: &str) -> Option<(String, String)> {
        let rest = dir.strip_prefix(&self.clone_root)?.strip_prefix('/')?;
        let mut parts = rest.split('/').filter(|p| !p.is_empty());
        let clone = parts.next()?;
        if clone.starts_with('.') {
            return None;
        }
        let rel: Vec<&str> = match parts.next() {
            None => vec![],
            Some(r) if r == self.repo => parts.collect(),
            Some(_) => return None,
        };
        Some((clone.to_string(), rel.join("/")))
    }

    /// `target` (`~/x`, `../y`, `/z`) from `base`, `.` and `..` resolved.
    pub fn resolve(&self, base: &str, target: &str) -> String {
        let t = target.trim_end_matches('/');
        let joined = if let Some(r) = t.strip_prefix("~/").or_else(|| t.strip_prefix("$HOME/")) {
            format!("{}/{r}", self.home)
        } else if t == "~" || t == "$HOME" || t.is_empty() {
            self.home.clone()
        } else if t.starts_with('/') {
            t.to_string()
        } else {
            format!("{base}/{t}")
        };
        let mut out: Vec<&str> = vec![];
        for p in joined.split('/') {
            match p {
                "" | "." => {}
                ".." => {
                    out.pop();
                }
                p => out.push(p),
            }
        }
        format!("/{}", out.join("/"))
    }
}

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
struct CloneState {
    commands: u32,
    edited: bool,
    pending: Vec<Pending>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Pending {
    line: String,
    /// The failing command's first words, to see it pass later.
    head: String,
    at: u32,
    fixes: Vec<usize>,
}

/// A shell call waiting for its result.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Call {
    id: String,
    command: String,
    dir: String,
}

/// Calls a log may leave waiting (interrupted ones never get a result).
const MAX_CALLS: usize = 64;
/// How much of a tool result is searched for a missing-artifact error.
const MAX_OUTPUT: usize = 20_000;

/// One session read so far: what it found, and what it needs to go on
/// from where it stopped (calls waiting for results, each clone's state).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Scan {
    pub obs: Vec<Obs>,
    states: BTreeMap<String, CloneState>,
    calls: Vec<Call>,
}

/// Which session a [`Scan`] reads, and where it started.
pub struct Who<'a> {
    pub source: &'a str,
    pub session: &'a str,
    /// The session's folder, for calls the log gives none.
    pub start: &'a str,
}

impl Scan {
    /// One thing a log line said.
    pub fn event(&mut self, ev: Ev, place: &Place, who: &Who) {
        match ev {
            Ev::Item(Item::Tool { id, view, cwd, .. }) => {
                let base = cwd.unwrap_or_else(|| who.start.to_string());
                match view {
                    Some(ToolView::Edit { path, .. } | ToolView::Write { path, .. }) => {
                        if let Some((c, _)) = place.locate(&place.resolve(&base, &path)) {
                            self.states.entry(c).or_default().edited = true;
                        }
                    }
                    Some(ToolView::Patch { .. }) => {
                        if let Some((c, _)) = place.locate(&base) {
                            self.states.entry(c).or_default().edited = true;
                        }
                    }
                    Some(ToolView::Shell { command }) => {
                        if self.calls.len() >= MAX_CALLS {
                            self.calls.remove(0);
                        }
                        self.calls.push(Call {
                            id,
                            command,
                            dir: base,
                        });
                    }
                    _ => {}
                }
            }
            Ev::Result { id, text, error, .. } => {
                // No id (agy): the oldest call still waiting.
                let i = if id.is_empty() {
                    (!self.calls.is_empty()).then_some(0)
                } else {
                    self.calls.iter().position(|c| c.id == id)
                };
                if let Some(i) = i {
                    let call = self.calls.remove(i);
                    let output = conv::clip(&text, MAX_OUTPUT);
                    self.shell_call(&call.command, &output, error, &call.dir, place, who);
                }
            }
            Ev::Item(_) => {}
        }
    }

    fn shell_call(&mut self, command: &str, output: &str, error: bool, base: &str, place: &Place, who: &Who) {
        let segs = shell::segments(command);
        let mut cur = base.to_string();
        let mut ran: Vec<Ran> = vec![];
        let n = segs.len();
        for (i, seg) in segs.iter().enumerate() {
            let w = shell::words(seg);
            let Some(first) = w.first() else { continue };
            if matches!(first.as_str(), "cd" | "pushd") {
                cur = place.resolve(&cur, w.get(1).map_or("~", String::as_str));
                continue;
            }
            let setup = classify::setup(&w);
            let dir = match setup.as_ref().and_then(|s| s.sub_dir.as_deref()) {
                Some(d) => place.resolve(&cur, d),
                None => cur.clone(),
            };
            let Some((clone, rel)) = place.locate(&dir) else {
                continue;
            };
            ran.push(Ran {
                clone,
                dir: rel,
                setup,
                head: w.iter().take(4).cloned().collect::<Vec<_>>().join(" "),
                last: i + 1 == n,
            });
        }
        if ran.is_empty() {
            return;
        }
        let failed = classify::failed(error, output);
        let mut seen: BTreeSet<&str> = BTreeSet::new();
        for r in &ran {
            if seen.insert(&r.clone) {
                let s = self.states.entry(r.clone.clone()).or_default();
                s.commands += 1;
                let now = s.commands;
                s.pending.retain(|p| now - p.at <= FIX_WINDOW);
            }
        }
        for r in &ran {
            let Some(setup) = &r.setup else { continue };
            let s = self.states.entry(r.clone.clone()).or_default();
            let ok = !failed || !r.last;
            let early = !s.edited && s.commands <= EARLY_COMMANDS;
            let fixes: Vec<usize> = (0..s.pending.len())
                .filter(|&i| classify::fits(&s.pending[i].line, setup))
                .collect();
            if !ok || !(early || !fixes.is_empty()) {
                continue;
            }
            let idx = self.obs.len();
            for &i in &fixes {
                s.pending[i].fixes.push(idx);
            }
            self.obs.push(Obs {
                clone: r.clone.clone(),
                source: who.source.to_string(),
                session: who.session.to_string(),
                dir: r.dir.clone(),
                command: setup.command(),
                key: setup.key.clone(),
                family: setup.family.clone(),
                kind: setup.kind,
                at: 0,
                early,
                error: fixes.first().map(|&i| s.pending[i].line.clone()),
                confirmed: false,
            });
        }
        // The command that failed, now passing: whatever ran between fixed it.
        let main = ran.iter().find(|r| r.setup.is_none()).or(ran.first());
        if let Some(m) = main {
            let s = self.states.entry(m.clone.clone()).or_default();
            // Output piped through `tail` exits 0: the error line is what tells.
            if let Some(line) = classify::missing_artifact(output).map(|l| l.replace(&place.home, "~")) {
                if !s.pending.iter().any(|p| p.head == m.head) {
                    s.pending.push(Pending {
                        line,
                        head: m.head.clone(),
                        at: s.commands,
                        fixes: vec![],
                    });
                }
            } else if !failed {
                let (done, rest): (Vec<_>, Vec<_>) = std::mem::take(&mut s.pending)
                    .into_iter()
                    .partition(|p| p.head == m.head);
                s.pending = rest;
                for p in done {
                    for i in p.fixes {
                        self.obs[i].confirmed = true;
                    }
                }
            }
        }
    }

    /// Reads the whole lines `path` gained past `offset`, at most about
    /// `budget` bytes of them. Returns the offset reached.
    pub fn read(
        &mut self,
        path: &Path,
        offset: u64,
        budget: u64,
        reader: conv::Reader,
        place: &Place,
        who: &Who,
    ) -> Result<u64> {
        let file = std::fs::File::open(path).with_context(|| format!("open {}", path.display()))?;
        let mut r = std::io::BufReader::with_capacity(256 * 1024, file);
        r.seek(SeekFrom::Start(offset))?;
        let mut pos = offset;
        let mut buf = Vec::with_capacity(64 * 1024);
        while pos - offset < budget {
            buf.clear();
            let n = r.read_until(b'\n', &mut buf)?;
            // A partial last line is still being written: read it next time.
            if n == 0 || buf.last() != Some(&b'\n') {
                break;
            }
            pos += n as u64;
            if (reader.relevant)(&buf) {
                for ev in (reader.parse)(&buf) {
                    self.event(ev, place, who);
                }
            }
        }
        Ok(pos)
    }
}

/// One segment of a shell call that ran in a clone.
struct Ran {
    clone: String,
    dir: String,
    setup: Option<Setup>,
    head: String,
    last: bool,
}

// ---- reading sessions ----------------------------------------------------------

/// The sessions that ran something in one of `place`'s clones.
fn touches(f: &Facts, place: &Place) -> bool {
    let pre = format!("{}/", place.clone_root);
    f.cwds
        .keys()
        .chain(f.mentions.keys())
        .any(|d| d.starts_with(&pre))
}

/// Bytes of session logs read in one call at most; the rest waits for the
/// next one, from where this one stopped.
pub const READ_BUDGET: u64 = 256 << 20;

const CACHE_VERSION: u32 = 5;

/// How far each session log was read, and what it gave: a later call reads
/// only what the logs gained since.
#[derive(Default, Serialize, Deserialize)]
struct Cache {
    version: u32,
    clone_root: String,
    logs: BTreeMap<String, Cached>,
}

#[derive(Serialize, Deserialize)]
struct Cached {
    offset: u64,
    scan: Scan,
}

/// Every setup command agents ran in this repo's clones, from the logs of
/// the last `CLOVE_SESSIONS_DAYS` days. Returns them, how many sessions
/// were read, and whether some logs still have bytes to read (past
/// [`READ_BUDGET`]).
///
/// The session index's refresh is the only walk: one stat per log. A log
/// whose size is where the last call stopped isn't opened; one that grew
/// is read from there, on this thread.
pub fn observe(c: &Clove) -> Result<(Vec<Obs>, usize, bool)> {
    let env = sessions::Env::user();
    let (idx, _) = sessions::Index::refresh_with(&env, 1)?;
    let place = Place::of(c);
    let path = crate::state_home().join("suggest").join(format!("{}.json", c.id));
    let mut cache: Cache = std::fs::read(&path)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .filter(|k: &Cache| k.version == CACHE_VERSION && k.clone_root == place.clone_root)
        .unwrap_or_default();
    let mut keep = BTreeMap::new();
    let mut obs = vec![];
    let mut read = 0;
    let mut budget = READ_BUDGET;
    let mut changed = cache.version != CACHE_VERSION;
    let mut partial = false;
    let mut todo = vec![];
    for (s, log, f) in idx.sessions() {
        let Some(reader) = s.conversation else { continue };
        if !touches(f, &place) {
            continue;
        }
        read += 1;
        let file = sessions::conversation_log(s, log, &f.id);
        // The index just stat'ed the log; only a transcript kept elsewhere (agy) needs its own.
        let size = match idx.files.get(&*log.to_string_lossy()) {
            Some(e) if file == log => e.size,
            _ => std::fs::metadata(&file).map_or(0, |m| m.len()),
        };
        let key = format!("{}#{}", file.display(), f.id);
        let entry = cache
            .logs
            .remove(&key)
            .filter(|e| e.offset <= size)
            .unwrap_or(Cached {
                offset: 0,
                scan: Scan::default(),
            });
        todo.push((size - entry.offset, s, reader, file, size, key, f, entry));
    }
    // Least left to read first: a coordinator's 500 MB log doesn't hold up
    // the subagents that worked in the clones.
    todo.sort_by_key(|t| t.0);
    for (left, s, reader, file, size, key, f, mut entry) in todo {
        if left > 0 {
            if budget == 0 {
                partial = true;
            } else {
                let who = Who {
                    source: s.id,
                    session: &f.id,
                    start: f.cwd.as_deref().unwrap_or_default(),
                };
                if let Ok(to) = entry.scan.read(&file, entry.offset, budget, reader, &place, &who) {
                    budget = budget.saturating_sub(to - entry.offset);
                    partial |= to < size && budget == 0;
                    changed |= to != entry.offset;
                    entry.offset = to;
                }
            }
        }
        obs.extend(entry.scan.obs.iter().cloned().map(|mut o| {
            o.at = f.first_at;
            o
        }));
        keep.insert(key, entry);
    }
    changed |= !cache.logs.is_empty();
    if changed {
        let data = serde_json::to_vec(&Cache {
            version: CACHE_VERSION,
            clone_root: place.clone_root,
            logs: keep,
        })?;
        if let Some(d) = path.parent() {
            std::fs::create_dir_all(d)?;
        }
        crate::util::write_atomic(&path, &data)?;
    }
    Ok((obs, read, partial))
}

// ---- suggestions ---------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Confidence {
    Low,
    Medium,
    High,
}

/// Where a suggested step belongs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Scope {
    /// `.clove.toml`: it uses only the repo's own files and tools.
    Team,
    /// `~/.config/clove/repos/<repo>.toml`: it names paths on this machine.
    You,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Counted {
    pub text: String,
    pub count: u32,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct SessionRef {
    pub source: String,
    pub id: String,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Evidence {
    pub clones: Vec<String>,
    pub sessions: Vec<SessionRef>,
    /// Times it ran.
    pub runs: u32,
    /// Clones where it ran before the agent's first edit.
    pub early: u32,
    /// Clones where it followed a missing-artifact error.
    pub fixes: u32,
    /// Clones where the failing command passed after it.
    pub confirmed: u32,
    /// The command lines, as run, most frequent first.
    pub commands: Vec<Counted>,
    /// The errors it followed.
    pub errors: Vec<Counted>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Suggestion {
    pub name: String,
    pub kind: Kind,
    /// Where it runs in the worktree ("" for the root).
    pub dir: String,
    pub step: Step,
    /// The step as an `[[add_step]]` table.
    pub toml: String,
    pub confidence: Confidence,
    pub score: u32,
    pub scope: Scope,
    pub evidence: Evidence,
}

/// A command agents keep running that a step already runs.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Covered {
    pub step: String,
    pub dir: String,
    pub command: String,
    pub clones: u32,
}

#[derive(Debug, Clone, Serialize, PartialEq, Default)]
pub struct Report {
    pub repo: String,
    /// Sessions read: the ones that ran something in a clone.
    pub sessions: usize,
    /// Clones they set something up in.
    pub clones: usize,
    pub suggestions: Vec<Suggestion>,
    pub covered: Vec<Covered>,
    /// Some logs had more to read than one call reads: the next goes on.
    pub partial: bool,
}

/// Ranked suggestions from `obs`, leaving out what `steps` already run.
/// `root` is the main checkout, read for watch paths.
pub fn suggest(obs: &[Obs], steps: &[Step], root: &Path) -> (Vec<Suggestion>, Vec<Covered>) {
    let mut families: BTreeMap<(String, String), Vec<&Obs>> = BTreeMap::new();
    for o in obs {
        families
            .entry((o.dir.clone(), o.family.clone()))
            .or_default()
            .push(o);
    }
    let have = step_setups(steps);
    let mut out = vec![];
    let mut covered = vec![];
    for ((dir, _), list) in families {
        let clones: BTreeSet<&str> = list.iter().map(|o| o.clone.as_str()).collect();
        if clones.len() < MIN_CLONES {
            continue;
        }
        // Each distinct command (by key), with the clones that ran it.
        let mut variants: BTreeMap<&str, Vec<&Obs>> = BTreeMap::new();
        for o in &list {
            variants.entry(o.key.as_str()).or_default().push(o);
        }
        let mut vs: Vec<(&str, Vec<&Obs>, usize)> = variants
            .into_iter()
            .map(|(k, v)| {
                let n = v.iter().map(|o| &o.clone).collect::<BTreeSet<_>>().len();
                (k, v, n)
            })
            .collect();
        vs.sort_by(|a, b| b.2.cmp(&a.2).then(b.1.len().cmp(&a.1.len())).then(a.0.cmp(b.0)));
        let mut picked: Vec<(&str, Vec<&Obs>)> = vec![];
        for (i, (k, v, n)) in vs.into_iter().enumerate() {
            let step = covering(&have, &dir, k, &v[0].family, v[0].kind)
                .or_else(|| covering_build(&have, root, &dir, &v[0].command));
            if let Some(step) = step {
                covered.push(Covered {
                    step: step.to_string(),
                    dir: dir.clone(),
                    command: most_common(&v),
                    clones: n as u32,
                });
                continue;
            }
            if i == 0 || n >= MIN_CLONES {
                picked.push((k, v));
            }
        }
        if picked.is_empty() {
            continue;
        }
        let kept: Vec<&Obs> = picked.iter().flat_map(|(_, v)| v.iter().copied()).collect();
        let clones: BTreeSet<&str> = kept.iter().map(|o| o.clone.as_str()).collect();
        if clones.len() < MIN_CLONES {
            continue;
        }
        let count_clones = |f: &dyn Fn(&Obs) -> bool| {
            kept.iter()
                .filter(|o| f(o))
                .map(|o| o.clone.as_str())
                .collect::<BTreeSet<_>>()
                .len() as u32
        };
        let early = count_clones(&|o: &Obs| o.early);
        let fixes = count_clones(&|o: &Obs| o.error.is_some());
        let confirmed = count_clones(&|o: &Obs| o.confirmed);
        let score = 3 * fixes + 2 * confirmed + early + clones.len() as u32 - 1;
        let confidence = if fixes >= 2 || (fixes >= 1 && confirmed >= 1) {
            Confidence::High
        } else if fixes >= 1 || clones.len() >= 3 {
            Confidence::Medium
        } else {
            Confidence::Low
        };
        let commands: Vec<String> = picked.iter().map(|(_, v)| most_common(v)).collect();
        let setups: Vec<Setup> = commands
            .iter()
            .filter_map(|c| classify::setup(&shell::words(c)))
            .collect();
        let kind = kept.iter().map(|o| o.kind).max().unwrap_or(Kind::Install);
        let joined = commands.join(" && ");
        let line = if dir.is_empty() {
            joined
        } else {
            format!("cd {} && {joined}", shell::quote(&dir))
        };
        let name = step_name(&dir, &setups, steps, &out);
        let step = Step {
            name: name.clone(),
            warm: Some(line.clone()),
            setup: Some(line.clone()),
            watch: guess_watch(root, &dir, &setups),
            ..Default::default()
        };
        let scope = if ["~", "$HOME", "/Users/", "/home/"]
            .iter()
            .any(|p| line.contains(p))
        {
            Scope::You
        } else {
            Scope::Team
        };
        let mut sessions: Vec<SessionRef> = vec![];
        for o in &kept {
            if !sessions.iter().any(|s| s.id == o.session) {
                sessions.push(SessionRef {
                    source: o.source.clone(),
                    id: o.session.clone(),
                });
            }
        }
        out.push(Suggestion {
            name,
            kind,
            dir: dir.clone(),
            toml: step_toml(&step),
            step,
            confidence,
            score,
            scope,
            evidence: Evidence {
                clones: clones.iter().map(|c| c.to_string()).collect(),
                sessions,
                runs: kept.len() as u32,
                early,
                fixes,
                confirmed,
                commands: counted(kept.iter().map(|o| o.command.as_str())),
                errors: counted(kept.iter().filter_map(|o| o.error.as_deref())),
            },
        });
    }
    out.sort_by(|a, b| {
        b.score
            .cmp(&a.score)
            .then(b.evidence.clones.len().cmp(&a.evidence.clones.len()))
            .then(a.name.cmp(&b.name))
    });
    covered.sort_by(|a, b| b.clones.cmp(&a.clones).then(a.step.cmp(&b.step)));
    (out, covered)
}

fn counted<'a>(it: impl Iterator<Item = &'a str>) -> Vec<Counted> {
    let mut m: BTreeMap<&str, u32> = BTreeMap::new();
    for t in it {
        *m.entry(t).or_default() += 1;
    }
    let mut v: Vec<Counted> = m
        .into_iter()
        .map(|(t, n)| Counted {
            text: t.to_string(),
            count: n,
        })
        .collect();
    v.sort_by(|a, b| b.count.cmp(&a.count).then(a.text.cmp(&b.text)));
    v.truncate(5);
    v
}

fn most_common(v: &[&Obs]) -> String {
    counted(v.iter().map(|o| o.command.as_str()))
        .into_iter()
        .next()
        .map(|c| c.text)
        .unwrap_or_default()
}

/// The setup commands each step runs, by folder.
fn step_setups(steps: &[Step]) -> Vec<(String, String, Setup)> {
    let place = Place {
        clone_root: String::new(),
        repo: String::new(),
        home: "/home".into(),
    };
    let mut out = vec![];
    for s in steps {
        for line in s.warm.iter().chain(s.setup.iter()) {
            let mut cur = "/".to_string();
            for seg in shell::segments(line) {
                let w = shell::words(&seg);
                match w.first().map(String::as_str) {
                    Some("cd" | "pushd") => {
                        cur = place.resolve(&cur, w.get(1).map_or("/", String::as_str));
                    }
                    Some(_) => {
                        if let Some(x) = classify::setup(&w) {
                            let dir = match &x.sub_dir {
                                Some(d) => place.resolve(&cur, d),
                                None => cur.clone(),
                            };
                            out.push((s.name.clone(), dir.trim_start_matches('/').to_string(), x));
                        }
                    }
                    None => {}
                }
            }
        }
    }
    out
}

/// The step that already runs this: the same command in the same folder,
/// or for an install, any install there.
fn covering<'a>(
    have: &'a [(String, String, Setup)],
    dir: &str,
    key: &str,
    family: &str,
    kind: Kind,
) -> Option<&'a str> {
    have.iter()
        .find(|(_, d, s)| {
            d == dir
                && (s.key == key
                    || (kind == Kind::Install && s.kind == Kind::Install)
                    || (s.family == family && (key == family || builds_all(s)))
                    || (kind == Kind::Codegen
                        && s.kind == Kind::Codegen
                        && classify::generator(key).is_some()
                        && classify::generator(key) == classify::generator(&s.command())))
        })
        .map(|(n, _, _)| n.as_str())
}

/// A step that runs its command for the whole project (`cargo build
/// --workspace`), not one package of it (`-p x`).
fn builds_all(s: &Setup) -> bool {
    s.key == s.family
        || !s.words.iter().any(|w| {
            matches!(w.as_str(), "-p" | "--package" | "--filter" | "-F") || w.starts_with("--package=")
        })
}

/// The step that already builds every workspace package a filtered build
/// (`pnpm --filter "app^..." build`) does, by folder.
fn covering_build<'a>(
    have: &'a [(String, String, Setup)],
    root: &Path,
    dir: &str,
    command: &str,
) -> Option<&'a str> {
    let x = classify::setup(&shell::words(command)).filter(|x| x.kind == Kind::Build)?;
    let want = workspace_filter(root, &classify::filter_of(&x.words)?)?;
    if want.is_empty() {
        return None;
    }
    have.iter()
        .filter(|(_, d, s)| d == dir && s.kind == Kind::Build)
        .find(|(_, _, s)| {
            classify::filter_of(&s.words)
                .and_then(|f| workspace_filter(root, &f))
                .is_some_and(|got| want.iter().all(|w| got.contains(w)))
        })
        .map(|(n, _, _)| n.as_str())
}

fn slug(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    out.trim_matches('-').to_string()
}

/// `prisma-generate-packages-backboard`, `build-backboard-deps`: unique
/// among `steps` and the suggestions made so far.
fn step_name(dir: &str, setups: &[Setup], steps: &[Step], taken: &[Suggestion]) -> String {
    let filter = setups.iter().find_map(|s| classify::filter_of(&s.words));
    let base = match (setups.first(), filter) {
        (Some(s), Some(f)) if s.kind == Kind::Build => {
            let pkg = f
                .trim_end_matches("...")
                .trim_end_matches('^')
                .rsplit('/')
                .next()
                .unwrap_or(&f)
                .to_string();
            format!("build-{}-deps", slug(&pkg))
        }
        (Some(s), _) => {
            let fam = s.family.replace(" run ", " ");
            if dir.is_empty() {
                slug(&fam)
            } else {
                format!("{}-{}", slug(&fam), slug(dir))
            }
        }
        (None, _) => format!("setup-{}", slug(dir)),
    };
    let mut name = base.clone();
    let mut n = 2;
    while steps.iter().any(|s| s.name == name) || taken.iter().any(|s| s.name == name) {
        name = format!("{base}-{n}");
        n += 1;
    }
    name
}

pub fn step_toml(step: &Step) -> String {
    let f = FileConfig {
        add_steps: vec![step.clone()],
        ..Default::default()
    };
    toml::to_string(&f).unwrap_or_default()
}

// ---- watch paths -----------------------------------------------------------------

const JS_LOCKS: &[&str] = &[
    "pnpm-lock.yaml",
    "package-lock.json",
    "yarn.lock",
    "bun.lock",
    "bun.lockb",
];

/// The files a step's commands read, as watch paths: when none of them
/// changed since the golden commit, a clone has what the step made.
pub fn guess_watch(root: &Path, dir: &str, setups: &[Setup]) -> Vec<String> {
    let at = |f: &str| {
        if dir.is_empty() {
            f.to_string()
        } else {
            format!("{dir}/{f}")
        }
    };
    let exists = |p: &str| root.join(p).exists();
    let mut w: Vec<String> = vec![];
    let add = |p: String, w: &mut Vec<String>| {
        if !w.iter().any(|x| p == *x || p.starts_with(&format!("{x}/"))) {
            w.push(p);
        }
    };
    for s in setups {
        let words = &s.words;
        let arg = |flag: &str| {
            words
                .iter()
                .position(|x| x == flag)
                .and_then(|i| words.get(i + 1).cloned())
                .or_else(|| {
                    words
                        .iter()
                        .find_map(|x| x.strip_prefix(&format!("{flag}=")).map(str::to_string))
                })
        };
        match s.family.as_str() {
            "prisma generate" => {
                let schema = arg("--schema").or_else(|| arg("--config"));
                match schema {
                    Some(p) => {
                        let p = at(&p);
                        // A schema folder (`prisma/schema/*.prisma`) or the file.
                        let parent = Path::new(&p).parent().map(|x| x.to_string_lossy().to_string());
                        match parent {
                            Some(par)
                                if !par.is_empty()
                                    && exists(&par)
                                    && Path::new(&par)
                                        .file_name()
                                        .is_some_and(|n| n == "prisma" || n == "schema") =>
                            {
                                add(par, &mut w)
                            }
                            _ => add(p, &mut w),
                        }
                    }
                    None => {
                        let d = at("prisma");
                        if exists(&d) {
                            add(d, &mut w);
                        } else {
                            add(at("schema.prisma"), &mut w);
                        }
                    }
                }
            }
            "buf generate" | "protoc" => {
                add(at("*.proto"), &mut w);
                if exists(&at("buf.gen.yaml")) {
                    add(at("buf.gen.yaml"), &mut w);
                }
            }
            "graphql-codegen" => {
                add(at("*.graphql"), &mut w);
                for f in ["codegen.ts", "codegen.yml", "codegen.yaml", "codegen.json"] {
                    if exists(&at(f)) {
                        add(at(f), &mut w);
                    }
                }
            }
            "go generate" => add(at("*.go"), &mut w),
            "go mod download" => {
                add(at("go.mod"), &mut w);
                add(at("go.sum"), &mut w);
            }
            "cargo build" | "cargo fetch" => {
                add(at("Cargo.lock"), &mut w);
                if s.family == "cargo build" {
                    add(at("*.rs"), &mut w);
                }
            }
            "uv sync" => {
                add(at("pyproject.toml"), &mut w);
                add(at("uv.lock"), &mut w);
            }
            "poetry install" => {
                add(at("pyproject.toml"), &mut w);
                add(at("poetry.lock"), &mut w);
            }
            "pip install" => {
                if let Some(r) = arg("-r").or_else(|| arg("--requirement")) {
                    add(at(&r), &mut w);
                } else {
                    add(at("pyproject.toml"), &mut w);
                }
            }
            "bundle install" => {
                add(at("Gemfile"), &mut w);
                add(at("Gemfile.lock"), &mut w);
            }
            f if f.ends_with(" install")
                && matches!(f.split(' ').next(), Some("pnpm" | "npm" | "yarn" | "bun")) =>
            {
                add(at("package.json"), &mut w);
                match JS_LOCKS.iter().find(|l| exists(&at(l))) {
                    Some(l) => add(at(l), &mut w),
                    None => {
                        if let Some(l) = JS_LOCKS.iter().find(|l| exists(l)) {
                            add(l.to_string(), &mut w);
                        }
                    }
                }
                if exists(&at("pnpm-workspace.yaml")) {
                    add(at("pnpm-workspace.yaml"), &mut w);
                }
            }
            _ => {
                if let Some(f) = classify::filter_of(words)
                    && let Some(dirs) = workspace_filter(root, &f)
                {
                    for d in dirs {
                        add(d, &mut w);
                    }
                    if let Some(l) = JS_LOCKS.iter().find(|l| exists(l)) {
                        add(l.to_string(), &mut w);
                    }
                } else if !dir.is_empty() {
                    add(dir.to_string(), &mut w);
                }
            }
        }
    }
    w
}

/// The workspace package folders a pnpm filter selects: `@r/app^...` its
/// dependencies (transitively), `@r/app...` it and them, `@r/app` itself.
/// None when the workspace or the package can't be read.
fn workspace_filter(root: &Path, filter: &str) -> Option<Vec<String>> {
    let pkgs = workspace_packages(root);
    // A folder selector: `./common/javascript/*`, `./packages/**`.
    if let Some(p) = filter.strip_prefix("./") {
        let p = p.trim_end_matches('*').trim_end_matches('/');
        let mut dirs: Vec<String> = pkgs
            .values()
            .map(|(d, _)| d.clone())
            .filter(|d| d == p || d.starts_with(&format!("{p}/")))
            .collect();
        dirs.sort();
        return Some(dirs);
    }
    let (name, deps, me) = if let Some(n) = filter.strip_suffix("^...") {
        (n, true, false)
    } else if let Some(n) = filter.strip_suffix("...") {
        (n, true, true)
    } else {
        (filter, false, true)
    };
    let start = pkgs.get(name)?;
    let mut out: BTreeSet<String> = BTreeSet::new();
    if me {
        out.insert(start.0.clone());
    }
    if deps {
        let mut todo: Vec<&str> = start.1.iter().map(String::as_str).collect();
        let mut seen: BTreeSet<&str> = BTreeSet::new();
        while let Some(d) = todo.pop() {
            if !seen.insert(d) {
                continue;
            }
            if let Some((dir, ds)) = pkgs.get(d) {
                out.insert(dir.clone());
                todo.extend(ds.iter().map(String::as_str));
            }
        }
    }
    Some(out.into_iter().collect())
}

/// Workspace packages by name: their folder and the names they depend on.
fn workspace_packages(root: &Path) -> HashMap<String, (String, Vec<String>)> {
    let text = std::fs::read_to_string(root.join("pnpm-workspace.yaml")).unwrap_or_default();
    let mut globs = vec![];
    let mut inside = false;
    for l in text.lines() {
        let t = l.trim();
        if !l.starts_with([' ', '-', '\t']) {
            inside = t.starts_with("packages:");
            continue;
        }
        if inside && let Some(g) = t.strip_prefix('-') {
            let g = g.trim().trim_matches(['"', '\'']);
            if !g.starts_with('!') {
                globs.push(g.to_string());
            }
        }
    }
    let mut dirs: Vec<String> = vec![];
    for g in globs {
        let g = g.trim_end_matches('/');
        if let Some(parent) = g.strip_suffix("/**") {
            collect_dirs(root, parent, 3, &mut dirs);
        } else if let Some(parent) = g.strip_suffix("/*") {
            collect_dirs(root, parent, 1, &mut dirs);
        } else {
            dirs.push(g.to_string());
        }
    }
    let mut out = HashMap::new();
    for d in dirs {
        let Ok(b) = std::fs::read(root.join(&d).join("package.json")) else {
            continue;
        };
        let Ok(v) = serde_json::from_slice::<serde_json::Value>(&b) else {
            continue;
        };
        let Some(name) = v.get("name").and_then(|n| n.as_str()) else {
            continue;
        };
        let deps: Vec<String> = ["dependencies", "devDependencies", "peerDependencies"]
            .iter()
            .filter_map(|k| v.get(*k).and_then(|x| x.as_object()))
            .flat_map(|o| o.keys().cloned())
            .collect();
        out.insert(name.to_string(), (d, deps));
    }
    out
}

fn collect_dirs(root: &Path, rel: &str, depth: u32, out: &mut Vec<String>) {
    if depth == 0 {
        return;
    }
    let Ok(rd) = std::fs::read_dir(root.join(rel)) else {
        return;
    };
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        if name.starts_with('.') || name == "node_modules" || !e.file_type().is_ok_and(|t| t.is_dir()) {
            continue;
        }
        let d = format!("{rel}/{name}");
        if e.path().join("package.json").is_file() {
            out.push(d.clone());
        }
        collect_dirs(root, &d, depth - 1, out);
    }
}

// ---- the repo's report -------------------------------------------------------------

impl Clove {
    /// Setup suggestions for this repo, from its clones' agent sessions.
    pub fn suggestions(&self) -> Result<Report> {
        let (obs, sessions, partial) = observe(self)?;
        let (suggestions, covered) = suggest(&obs, &self.config.steps, &self.root);
        Ok(Report {
            repo: self.name.clone(),
            sessions,
            partial,
            clones: obs.iter().map(|o| &o.clone).collect::<BTreeSet<_>>().len(),
            suggestions,
            covered,
        })
    }

    /// Adds a suggested step to the personal config for this repo
    /// (`~/.config/clove/repos/<repo>.toml`), the rest of the file as it was.
    /// Refuses when a step of that name is already configured.
    pub fn apply_suggestion(&self, s: &Suggestion) -> Result<PathBuf> {
        let path = crate::settings::Layer::You.path(&self.root, &self.name);
        add_step_to(&path, &s.step)?;
        Ok(path)
    }
}

/// Appends `step` as an `[[add_step]]` to the config file at `path`.
pub fn add_step_to(path: &Path, step: &Step) -> Result<()> {
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e).with_context(|| format!("read {}", path.display())),
    };
    let current: FileConfig = toml::from_str(&text).with_context(|| format!("parse {}", path.display()))?;
    if current
        .steps
        .iter()
        .chain(&current.add_steps)
        .any(|s| s.name == step.name)
    {
        bail!("{} already has a step named {}", path.display(), step.name);
    }
    let mut out = text.trim_end().to_string();
    if !out.is_empty() {
        out.push_str("\n\n");
    }
    out.push_str(&step_toml(step));
    toml::from_str::<FileConfig>(&out).context("the new config doesn't parse")?;
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d)?;
    }
    crate::util::write_atomic(path, out.as_bytes())
}

/// A line of text, at most `max` characters.
pub(crate) fn one_line(s: &str, max: usize) -> String {
    sessions::one_line(s, max)
}

#[cfg(test)]
mod tests;
