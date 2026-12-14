//! PR attention: an open PR whose checks fail, whose review asks for
//! changes or leaves threads open, or that conflicts with its base. It rides
//! on the PR watcher's one request per repo (see `forge`), and
//! everything here reads the cache it writes, so nothing asks GitHub.

use crate::prune::{MergeCheck, Pr, PrState, PrWatch, PruneCache, Verdict};
use crate::repo::{CloneMeta, read_json, state_home, write_json};
use crate::util::now_unix;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// One thing that needs a person or an agent on the PR.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Reason {
    ChecksFailing { jobs: Vec<String> },
    ChangesRequested,
    UnresolvedThreads { count: u32 },
    Conflicts,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Attention {
    pub reasons: Vec<Reason>,
    /// "CI failing in rust-linux; review requests changes".
    pub summary: String,
}

impl Attention {
    pub fn new(reasons: Vec<Reason>) -> Option<Self> {
        if reasons.is_empty() {
            return None;
        }
        let summary = reasons.iter().map(Reason::text).collect::<Vec<_>>().join("; ");
        Some(Self { reasons, summary })
    }

    /// What "new since last seen" compares. A failing check is tied to the
    /// PR head, so a push that fails again counts as new.
    pub fn keys(&self, head_oid: &str) -> Vec<String> {
        self.reasons
            .iter()
            .map(|r| match r {
                Reason::ChecksFailing { jobs } => format!("ci:{}:{}", short(head_oid), jobs.join(",")),
                Reason::ChangesRequested => "changes".into(),
                Reason::UnresolvedThreads { count } => format!("threads:{count}"),
                Reason::Conflicts => "conflicts".into(),
            })
            .collect()
    }
}

impl Reason {
    pub fn text(&self) -> String {
        match self {
            Reason::ChecksFailing { jobs } if jobs.is_empty() => "CI failing".into(),
            Reason::ChecksFailing { jobs } => {
                let mut shown = jobs.iter().take(3).cloned().collect::<Vec<_>>().join(", ");
                if jobs.len() > 3 {
                    shown.push_str(&format!(" +{}", jobs.len() - 3));
                }
                format!("CI failing in {shown}")
            }
            Reason::ChangesRequested => "review requests changes".into(),
            Reason::UnresolvedThreads { count } => {
                format!(
                    "{count} unresolved review thread{}",
                    if *count == 1 { "" } else { "s" }
                )
            }
            Reason::Conflicts => "merge conflicts".into(),
        }
    }
}

fn short(oid: &str) -> &str {
    &oid[..oid.len().min(12)]
}

/// What the user and each agent were last shown, per clone.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Seen {
    /// "<who>/<clone>" to the keys shown then.
    shown: BTreeMap<String, Vec<String>>,
    /// "<who>/<session>/<clone>/<merged|closed>:<PR>" to when it was told.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    told: BTreeMap<String, u64>,
}

fn seen_path(state: &Path) -> PathBuf {
    state.join("attention-seen.json")
}

/// Whether `keys` hold anything `who` (`you`, `claude`, `pi`) was not shown
/// for `clone`. With `record`, they become what it was shown, so the next
/// call says false until something changes (a reason gone and back is new).
pub fn news(state: &Path, who: &str, clone: &str, keys: &[String], record: bool) -> bool {
    let path = seen_path(state);
    let mut seen: Seen = read_json(&path).ok().flatten().unwrap_or_default();
    let id = format!("{who}/{clone}");
    let old = seen.shown.get(&id).cloned().unwrap_or_default();
    let new = keys.iter().any(|k| !old.contains(k));
    if record && old != keys {
        if keys.is_empty() {
            seen.shown.remove(&id);
        } else {
            seen.shown.insert(id, keys.to_vec());
        }
        let _ = write_json(&path, &seen);
    }
    new
}

/// A check older than this is not told to an agent: without the service
/// the cache can sit for days.
pub const HOOK_MAX_AGE_SECS: u64 = 3600;

/// How long after clove removed a clone its session still hears how the
/// PR ended: an agent may call its next tool hours after auto-prune.
pub const REMOVED_TELL_SECS: u64 = 3 * 86_400;

/// How long a merged or closed notice stays recorded as told.
const TOLD_KEEP_SECS: u64 = 30 * 86_400;

/// An agent session as its agent names it: `claude` and the id Claude Code
/// puts in hook input (`session_id`) and commands' environment
/// (`CLAUDE_CODE_SESSION_ID`), or `pi` and Pi's (`PI_SESSION_ID`).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AgentSession {
    pub agent: String,
    pub id: String,
}

const SESSION_ENV: [(&str, &str); 2] = [("claude", "CLAUDE_CODE_SESSION_ID"), ("pi", "PI_SESSION_ID")];

impl AgentSession {
    /// `<agent>:<id>`.
    pub fn parse(s: &str) -> Option<Self> {
        let (agent, id) = s.split_once(':')?;
        (!agent.is_empty() && !id.is_empty()).then(|| Self {
            agent: agent.into(),
            id: id.into(),
        })
    }

    /// The sessions whose command this process is, from their environment.
    pub fn from_env() -> Vec<Self> {
        from_vars(|k| std::env::var(k).ok())
    }
}

fn from_vars(var: impl Fn(&str) -> Option<String>) -> Vec<AgentSession> {
    SESSION_ENV
        .iter()
        .filter_map(|(agent, key)| {
            Some(AgentSession {
                agent: agent.to_string(),
                id: var(key).filter(|v| !v.is_empty())?,
            })
        })
        .collect()
}

/// What to tell agent `who` (in session `session` when its hook names one)
/// working in `dir`, read from clove's state files alone (no git, no
/// config): attention on the PR of the clone `dir` is in, or of a clone
/// the session made, once per change; and once per session that such a PR
/// was merged or closed, even after clove removed the clone. None: nothing new.
pub fn tell(dir: Option<&Path>, who: &str, session: Option<&str>) -> Option<String> {
    tell_in(&state_home(), dir, who, session)
}

fn tell_in(home: &Path, dir: Option<&Path>, who: &str, session: Option<&str>) -> Option<String> {
    let me = session.map(|id| AgentSession {
        agent: who.into(),
        id: id.into(),
    });
    // A removed clone's folder is gone, so its raw path counts too.
    let canon = dir.and_then(|d| d.canonicalize().ok());
    let in_dir =
        |p: &Path| dir.is_some_and(|d| d.starts_with(p)) || canon.as_ref().is_some_and(|d| d.starts_with(p));
    let made = |by: &[AgentSession]| me.as_ref().is_some_and(|s| by.contains(s));
    let mut out = vec![];
    let repos = std::fs::read_dir(home.join("repos")).ok()?;
    for repo in repos.flatten() {
        let state = repo.path();
        let metas: Vec<CloneMeta> = std::fs::read_dir(state.join("clones"))
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|c| read_json::<CloneMeta>(&c.path().join("meta.json")).ok().flatten())
            .collect();
        let mine: Vec<(&CloneMeta, bool)> = metas
            .iter()
            .filter_map(|m| {
                let here = in_dir(&m.mount);
                (here || made(&m.made_by)).then_some((m, here))
            })
            .collect();
        let cache: Option<PruneCache> = if mine.is_empty() {
            None
        } else {
            read_json(&state.join("prune.json")).ok().flatten()
        };
        let watch: Option<PrWatch> = read_json(&state.join("pr-watch.json")).ok().flatten();
        let auto = watch.is_some_and(|w| w.live() && w.auto_prune);
        for (m, here) in &mine {
            let check = cache
                .as_ref()
                .and_then(|c| c.checks.iter().find(|k| k.clone == m.name));
            let checked_at = cache.as_ref().map_or(0, |c| c.checked_at);
            let subject = if *here {
                "this clone".to_string()
            } else {
                format!("clone {}", m.name)
            };
            out.extend(live_notice(
                &state, who, session, m, &subject, check, checked_at, auto,
            ));
        }
        if me.is_none() && (dir.is_none() || mine.iter().any(|(_, here)| *here)) {
            continue;
        }
        let here_live = mine.iter().any(|(_, here)| *here);
        let mut seen_names: Vec<String> = metas.iter().map(|m| m.name.clone()).collect();
        for e in crate::history::removed_with_pr(&state, now_unix().saturating_sub(REMOVED_TELL_SECS)) {
            if seen_names.contains(&e.name) {
                continue;
            }
            let here = !here_live && in_dir(&e.path);
            if !here && !made(&e.made_by) {
                continue;
            }
            let Some(p) = e.pr.as_ref().filter(|p| p.state != PrState::Open) else {
                continue;
            };
            if !first_telling(&state, who, session, &e.name, p) {
                continue;
            }
            let subject = if here {
                "this clone".to_string()
            } else {
                format!("clone {}", e.name)
            };
            let ended = match p.state {
                PrState::Merged => "was merged",
                _ => "was closed without merging",
            };
            out.push(format!(
                "clove: PR #{} for {subject} {ended}, and the clone is gone ({}; `clove log` lists it). Nothing left to do on it.",
                p.number,
                e.by.label(),
            ));
            seen_names.push(e.name.clone());
        }
    }
    (!out.is_empty()).then(|| out.join("\n"))
}

/// Attention on a live clone's open PR, or how its PR ended.
#[allow(clippy::too_many_arguments)]
fn live_notice(
    state: &Path,
    who: &str,
    session: Option<&str>,
    m: &CloneMeta,
    subject: &str,
    check: Option<&MergeCheck>,
    checked_at: u64,
    auto: bool,
) -> Option<String> {
    let fresh = now_unix().saturating_sub(checked_at) < HOOK_MAX_AGE_SECS;
    let pr = check.and_then(|c| c.pr.as_ref());
    let open = pr.filter(|p| p.state == PrState::Open && fresh);
    let att = open.and_then(|p| p.attention.as_ref());
    let keys = match (open, att) {
        (Some(p), Some(a)) => a.keys(&p.head_oid),
        _ => vec![],
    };
    if news(state, who, &m.name, &keys, true)
        && let (Some(p), Some(a)) = (open, att)
    {
        return Some(message(p.number, a, subject));
    }
    let (check, p) = (check?, pr.filter(|p| p.state != PrState::Open)?);
    if !first_telling(state, who, session, &m.name, p) {
        return None;
    }
    let n = p.number;
    let name = &m.name;
    Some(match (&p.state, check.verdict) {
        (PrState::Merged, Verdict::Prune) if auto => format!(
            "clove: PR #{n} for {subject} was merged. Nothing left to do on it; clove removes the clone on its own once git has been quiet in it for an hour (`clove log` lists removed clones)."
        ),
        (PrState::Merged, Verdict::Prune) => format!(
            "clove: PR #{n} for {subject} was merged. Nothing left to do on it; `clove rm {name}` removes the clone."
        ),
        (PrState::Merged, _) => {
            let why = check
                .reason
                .split_once(", but ")
                .map_or(check.reason.as_str(), |(_, w)| w);
            format!(
                "clove: PR #{n} for {subject} was merged, but clove keeps the clone ({why}); `clove rm {name}` removes it once that is no longer needed."
            )
        }
        _ => format!(
            "clove: PR #{n} for {subject} was closed without merging. `clove rm {name}` removes the clone if the work is dropped."
        ),
    })
}

/// Whether `who`'s session has not been told yet how `clone`'s PR `p`
/// ended; records that it now is.
fn first_telling(state: &Path, who: &str, session: Option<&str>, clone: &str, p: &Pr) -> bool {
    let path = seen_path(state);
    let mut seen: Seen = read_json(&path).ok().flatten().unwrap_or_default();
    let ended = if p.state == PrState::Merged {
        "merged"
    } else {
        "closed"
    };
    let key = format!("{who}/{}/{clone}/{ended}:{}", session.unwrap_or("-"), p.number);
    if seen.told.contains_key(&key) {
        return false;
    }
    let now = now_unix();
    seen.told.retain(|_, at| now.saturating_sub(*at) < TOLD_KEEP_SECS);
    seen.told.insert(key, now);
    let _ = write_json(&path, &seen);
    true
}

/// The line an agent gets.
pub fn message(number: u32, a: &Attention, subject: &str) -> String {
    format!(
        "clove: PR #{number} for {subject} needs attention: {}. `clove prs --json` has the details.",
        a.summary
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn many_jobs_are_cut_in_the_summary() {
        let a = Attention::new(vec![Reason::ChecksFailing {
            jobs: ["a", "b", "c", "d", "e"].map(String::from).to_vec(),
        }])
        .unwrap();
        assert_eq!(a.summary, "CI failing in a, b, c +2");
    }

    /// A state home with one repo, one clone mounted at `<tmp>/mnt/c`, and
    /// a PR check made `age` seconds ago.
    fn home_with(pr: Option<crate::Pr>, age: u64) -> (tempfile::TempDir, PathBuf) {
        home_full(pr, crate::Verdict::Keep, "PR #42 open", json!([]), age)
    }

    fn home_full(
        pr: Option<crate::Pr>,
        verdict: crate::Verdict,
        reason: &str,
        made_by: serde_json::Value,
        age: u64,
    ) -> (tempfile::TempDir, PathBuf) {
        let t = tempfile::tempdir().unwrap();
        let mount = t.path().join("mnt").join("c");
        std::fs::create_dir_all(mount.join("repo").join("src")).unwrap();
        let mount = mount.canonicalize().unwrap();
        let state = t.path().join("home").join("repos").join("repo-1");
        let meta = json!({"name": "c", "branch": "feat/x", "path": mount.join("repo"), "mount": mount,
            "base": "origin/main", "golden_commit": "g", "golden_generation": 1, "created_at": 1, "timings": [],
            "made_by": made_by});
        write_json(&state.join("clones").join("c").join("meta.json"), &meta).unwrap();
        let check = MergeCheck {
            clone: "c".into(),
            branch: Some("feat/x".into()),
            head: Some("abc".into()),
            pr,
            verdict,
            reason: reason.into(),
            own_bytes: 0,
        };
        let cache = PruneCache {
            checked_at: now_unix() - age,
            checks: vec![check],
            worktrees: vec![],
        };
        write_json(&state.join("prune.json"), &cache).unwrap();
        (t, mount)
    }

    fn open_pr(reasons: Vec<Reason>, head: &str) -> crate::Pr {
        crate::Pr {
            number: 42,
            state: crate::PrState::Open,
            head_oid: head.into(),
            title: "t".into(),
            url: "u".into(),
            attention: Attention::new(reasons),
        }
    }

    #[test]
    fn hook_tells_once_per_change_from_the_cache() {
        let ci = Reason::ChecksFailing {
            jobs: vec!["rust-linux".into()],
        };
        let (t, mount) = home_with(
            Some(open_pr(vec![ci.clone(), Reason::ChangesRequested], "abc")),
            10,
        );
        let home = t.path().join("home");
        let inside = mount.join("repo").join("src");
        assert_eq!(
            tell_in(&home, Some(&inside), "claude", None).as_deref(),
            Some(
                "clove: PR #42 for this clone needs attention: CI failing in rust-linux; review requests changes. `clove prs --json` has the details."
            )
        );
        // Every later prompt or tool call: quiet until something changes.
        assert_eq!(tell_in(&home, Some(&inside), "claude", None), None);
        assert_eq!(tell_in(&home, Some(&mount), "claude", None), None);
        // Pi has not been told.
        assert!(tell_in(&home, Some(&inside), "pi", None).is_some());
        // Outside any clone: nothing.
        assert_eq!(tell_in(&home, Some(t.path()), "claude", None), None);

        // A new push fails again: new.
        let (t2, mount2) = home_with(Some(open_pr(vec![ci.clone()], "def")), 10);
        let home2 = t2.path().join("home");
        news(
            &home2.join("repos").join("repo-1"),
            "claude",
            "c",
            &["ci:abc:rust-linux".into()],
            true,
        );
        assert!(tell_in(&home2, Some(&mount2), "claude", None).is_some());
    }

    #[test]
    fn hook_ignores_a_stale_cache_and_a_green_pr() {
        let ci = Reason::ChecksFailing { jobs: vec![] };
        let (t, mount) = home_with(Some(open_pr(vec![ci], "abc")), HOOK_MAX_AGE_SECS + 5);
        assert_eq!(
            tell_in(&t.path().join("home"), Some(&mount), "claude", None),
            None
        );
        let (t, mount) = home_with(Some(open_pr(vec![], "abc")), 10);
        assert_eq!(
            tell_in(&t.path().join("home"), Some(&mount), "claude", None),
            None
        );
        let (t, mount) = home_with(None, 10);
        assert_eq!(
            tell_in(&t.path().join("home"), Some(&mount), "claude", None),
            None
        );
    }

    #[test]
    fn news_only_on_change_and_per_viewer() {
        let dir = tempfile::tempdir().unwrap();
        let s = dir.path();
        let k1 = vec!["ci:abc:x".to_string()];
        assert!(news(s, "claude", "c", &k1, true));
        assert!(!news(s, "claude", "c", &k1, true));
        // Another viewer, or another clone, has its own record.
        assert!(news(s, "you", "c", &k1, false));
        assert!(news(s, "claude", "d", &k1, false));
        // A reason added is new; one taken away is not.
        let k2 = vec!["ci:abc:x".to_string(), "conflicts".to_string()];
        assert!(news(s, "claude", "c", &k2, true));
        assert!(!news(s, "claude", "c", &k1, true));
        // Gone, then back: new again.
        assert!(!news(s, "claude", "c", &[], true));
        assert!(news(s, "claude", "c", &k1, true));
    }

    fn ended_pr(state: crate::PrState) -> crate::Pr {
        crate::Pr {
            state,
            ..open_pr(vec![], "abc")
        }
    }

    fn claude_made() -> serde_json::Value {
        json!([{"agent": "claude", "id": "s1"}])
    }

    #[test]
    fn merged_is_told_once_per_session_in_the_clone() {
        let (t, mount) = home_full(
            Some(ended_pr(crate::PrState::Merged)),
            crate::Verdict::Prune,
            "PR #42 merged",
            json!([]),
            HOOK_MAX_AGE_SECS + 5,
        );
        let home = t.path().join("home");
        let merged = "clove: PR #42 for this clone was merged. Nothing left to do on it; `clove rm c` removes the clone.";
        assert_eq!(
            tell_in(&home, Some(&mount), "claude", Some("a")).as_deref(),
            Some(merged)
        );
        assert_eq!(tell_in(&home, Some(&mount), "claude", Some("a")), None);
        // Another session in the same clone hears it too, once.
        assert_eq!(
            tell_in(&home, Some(&mount), "claude", Some("b")).as_deref(),
            Some(merged)
        );
        assert_eq!(tell_in(&home, Some(&mount), "claude", Some("b")), None);
        assert!(tell_in(&home, Some(&mount), "pi", None).is_some());
        assert_eq!(tell_in(&home, Some(&mount), "pi", None), None);
    }

    #[test]
    fn merged_says_auto_prune_takes_it_when_the_watcher_prunes() {
        let (t, mount) = home_full(
            Some(ended_pr(crate::PrState::Merged)),
            crate::Verdict::Prune,
            "PR #42 merged",
            json!([]),
            10,
        );
        let home = t.path().join("home");
        let watch = PrWatch {
            ticked_at: now_unix(),
            auto_prune: true,
        };
        write_json(&home.join("repos").join("repo-1").join("pr-watch.json"), &watch).unwrap();
        let text = tell_in(&home, Some(&mount), "claude", None).unwrap();
        assert!(text.contains("clove removes the clone on its own"), "{text}");
    }

    #[test]
    fn merged_with_work_after_it_and_closed_say_so() {
        let (t, mount) = home_full(
            Some(ended_pr(crate::PrState::Merged)),
            crate::Verdict::Review,
            "PR #42 merged, but 2 commits after it",
            json!([]),
            10,
        );
        assert_eq!(
            tell_in(&t.path().join("home"), Some(&mount), "claude", None).as_deref(),
            Some(
                "clove: PR #42 for this clone was merged, but clove keeps the clone (2 commits after it); `clove rm c` removes it once that is no longer needed."
            )
        );
        let (t, mount) = home_full(
            Some(ended_pr(crate::PrState::Closed)),
            crate::Verdict::Keep,
            "PR #42 closed, not merged",
            json!([]),
            10,
        );
        assert_eq!(
            tell_in(&t.path().join("home"), Some(&mount), "claude", None).as_deref(),
            Some(
                "clove: PR #42 for this clone was closed without merging. `clove rm c` removes the clone if the work is dropped."
            )
        );
    }

    #[test]
    fn the_session_that_made_a_clone_hears_from_anywhere() {
        let ci = Reason::ChecksFailing {
            jobs: vec!["lint".into()],
        };
        let (t, _) = home_full(
            Some(open_pr(vec![ci], "abc")),
            crate::Verdict::Keep,
            "PR #42 open",
            claude_made(),
            10,
        );
        let home = t.path().join("home");
        let elsewhere = t.path();
        assert_eq!(
            tell_in(&home, Some(elsewhere), "claude", Some("s1")).as_deref(),
            Some(
                "clove: PR #42 for clone c needs attention: CI failing in lint. `clove prs --json` has the details."
            )
        );
        // Another session, or one the hook can't name, isn't the maker.
        assert_eq!(tell_in(&home, Some(elsewhere), "claude", Some("s2")), None);
        assert_eq!(tell_in(&home, Some(elsewhere), "claude", None), None);
        assert_eq!(tell_in(&home, None, "pi", Some("s1")), None);

        let (t, _) = home_full(
            Some(ended_pr(crate::PrState::Merged)),
            crate::Verdict::Prune,
            "PR #42 merged",
            claude_made(),
            10,
        );
        let home = t.path().join("home");
        let text = tell_in(&home, None, "claude", Some("s1")).unwrap();
        assert!(
            text.starts_with("clove: PR #42 for clone c was merged."),
            "{text}"
        );
        assert_eq!(tell_in(&home, None, "claude", Some("s1")), None);
    }

    /// The state after clove removed clone `c`: no meta, a history line.
    fn pruned(t: &tempfile::TempDir, mount: &Path, at: u64) {
        let state = t.path().join("home").join("repos").join("repo-1");
        std::fs::remove_dir_all(state.join("clones")).unwrap();
        std::fs::remove_dir_all(mount).unwrap();
        let e = crate::history::Removed {
            at,
            kind: crate::history::Kind::Clone,
            name: "c".into(),
            path: mount.join("repo"),
            branch: Some("feat/x".into()),
            head: Some("abc".into()),
            by: crate::history::By::AutoPrune,
            reason: Some("PR #42 merged".into()),
            branch_deleted: true,
            trash: None,
            pr: Some(ended_pr(crate::PrState::Merged)),
            made_by: vec![AgentSession::parse("claude:s1").unwrap()],
        };
        let other = crate::history::Removed {
            name: "old".into(),
            pr: None,
            ..e.clone()
        };
        let lines = [&other, &e].map(|e| serde_json::to_string(e).unwrap()).join("\n");
        std::fs::write(state.join("history.jsonl"), lines + "\n").unwrap();
    }

    #[test]
    fn a_pruned_clone_is_still_told_once_from_the_log() {
        let (t, mount) = home_with(None, 10);
        let home = t.path().join("home");
        pruned(&t, &mount, now_unix() - 600);
        let gone = "clove: PR #42 for clone c was merged, and the clone is gone (auto-pruned; `clove log` lists it). Nothing left to do on it.";
        assert_eq!(tell_in(&home, None, "claude", Some("s1")).as_deref(), Some(gone));
        assert_eq!(tell_in(&home, None, "claude", Some("s1")), None);
        assert_eq!(tell_in(&home, None, "claude", Some("s2")), None);
        // A session whose folder was the clone's, by path.
        let inside = mount.join("repo").join("src");
        let text = tell_in(&home, Some(&inside), "pi", None).unwrap();
        assert!(
            text.starts_with("clove: PR #42 for this clone was merged, and the clone is gone"),
            "{text}"
        );
        assert_eq!(tell_in(&home, Some(&inside), "pi", None), None);
    }

    #[test]
    fn a_session_told_before_the_prune_is_not_told_again() {
        let (t, mount) = home_full(
            Some(ended_pr(crate::PrState::Merged)),
            crate::Verdict::Prune,
            "PR #42 merged",
            claude_made(),
            10,
        );
        let home = t.path().join("home");
        assert!(tell_in(&home, None, "claude", Some("s1")).is_some());
        pruned(&t, &mount, now_unix());
        assert_eq!(tell_in(&home, None, "claude", Some("s1")), None);
    }

    #[test]
    fn an_old_removal_is_not_told() {
        let (t, mount) = home_with(None, 10);
        pruned(&t, &mount, now_unix() - REMOVED_TELL_SECS - 5);
        assert_eq!(tell_in(&t.path().join("home"), None, "claude", Some("s1")), None);
    }

    #[test]
    fn sessions_come_from_each_agents_environment() {
        let env = |k: &str| match k {
            "CLAUDE_CODE_SESSION_ID" => Some("c1".to_string()),
            "PI_SESSION_ID" => Some(String::new()),
            _ => None,
        };
        assert_eq!(from_vars(env), vec![AgentSession::parse("claude:c1").unwrap()]);
        assert_eq!(AgentSession::parse("pi:x:y").unwrap().id, "x:y");
        assert_eq!(AgentSession::parse("pi:"), None);
        assert_eq!(AgentSession::parse("nope"), None);
    }
}
