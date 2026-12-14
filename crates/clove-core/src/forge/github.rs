//! GitHub through its CLI, `gh`: one GraphQL request for every branch's
//! PR, and `gh pr close`.

use super::Forge;
use crate::attention::{Attention, Reason};
use crate::git;
use crate::prune::{Pr, PrState};
use crate::util::now_unix;
use anyhow::{Context, Result, bail};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

pub(super) struct GitHub {
    root: PathBuf,
    owner: String,
    repo: String,
}

impl GitHub {
    /// The base's remote when it is on GitHub and `gh` exists, or why not.
    pub(super) fn detect(root: &Path, base: &str) -> Result<Self, String> {
        let Some((owner, repo)) = github_remote(root, base) else {
            return Err("no GitHub remote".into());
        };
        if !which("gh") {
            return Err("`gh` (GitHub's CLI) is not installed".into());
        }
        Ok(Self {
            root: root.to_path_buf(),
            owner,
            repo,
        })
    }
}

impl Forge for GitHub {
    fn name(&self) -> &'static str {
        "GitHub"
    }

    fn lookup_prs(&self, asks: &[(String, String)]) -> Result<BTreeMap<String, Pr>> {
        lookup_prs(&self.root, &self.owner, &self.repo, asks)
    }

    fn close_pr(&self, number: u32, comment: Option<&str>) -> Result<()> {
        let mut args = vec!["pr".to_string(), "close".into(), number.to_string()];
        if let Some(c) = comment {
            args.extend(["--comment".into(), c.to_string()]);
        }
        args.extend(["-R".into(), format!("{}/{}", self.owner, self.repo)]);
        let out = Command::new("gh")
            .current_dir(&self.root)
            .args(&args)
            .output()
            .context("running gh")?;
        if !out.status.success() {
            bail!(
                "gh pr close {number}: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            );
        }
        Ok(())
    }

    fn pr_ref(&self, number: u32) -> String {
        pr_ref(number)
    }
}

/// GitHub keeps every PR's head here, even after its branch is deleted.
pub(super) fn pr_ref(number: u32) -> String {
    format!("refs/pull/{number}/head")
}

/// (owner, repo) of the base's remote when it is on GitHub.
fn github_remote(root: &Path, base: &str) -> Option<(String, String)> {
    let remote = git::split_remote_ref(root, base)
        .map(|(r, _)| r)
        .unwrap_or_else(|| "origin".into());
    let url = git::out(root, &["remote", "get-url", &remote]).ok()?;
    let path = url
        .trim()
        .strip_prefix("git@github.com:")
        .or_else(|| url.trim().strip_prefix("https://github.com/"))
        .or_else(|| url.trim().strip_prefix("ssh://git@github.com/"))?;
    let (owner, repo) = path
        .trim_end_matches('/')
        .trim_end_matches(".git")
        .split_once('/')?;
    Some((owner.to_string(), repo.to_string()))
}

fn which(bin: &str) -> bool {
    std::env::var_os("PATH").is_some_and(|p| std::env::split_paths(&p).any(|d| d.join(bin).is_file()))
}

/// How long one GraphQL request may take before clove gives up on it.
const GH_TIMEOUT: Duration = Duration::from_secs(20);

/// The GraphQL query for every (id, branch), and which alias answers for
/// which id: PRs whose head is the branch (newest first), or the PR itself
/// for `pr/N` branches, with what PR attention needs.
fn prs_query(
    owner: &str,
    repo: &str,
    asks: &[(String, String)],
) -> Result<(String, BTreeMap<String, String>)> {
    let fields = format!(
        "number state headRefOid title url isCrossRepository {}",
        GRAPHQL_FIELDS
    );
    let mut parts = vec![];
    let mut keys = BTreeMap::new();
    for (n, (id, b)) in asks.iter().enumerate() {
        let key = format!("c{n}");
        let pr_number = b.strip_prefix("pr/").and_then(|s| s.parse::<u32>().ok());
        parts.push(match pr_number {
            Some(num) => format!("{key}: pullRequest(number: {num}) {{ {fields} }}"),
            None => format!(
                "{key}: pullRequests(headRefName: {}, first: 5, orderBy: {{field: CREATED_AT, direction: DESC}}) {{ nodes {{ {fields} }} }}",
                serde_json::to_string(b)?
            ),
        });
        keys.insert(key, id.clone());
    }
    let query = format!(
        "query {{ repository(owner: {}, name: {}) {{ {} }} }}",
        serde_json::to_string(owner)?,
        serde_json::to_string(repo)?,
        parts.join(" ")
    );
    Ok((query, keys))
}

/// One GraphQL request for every (id, branch), PRs by id out. Same-repo
/// PRs only, unless asked for by number. Retries what may pass on a second
/// try; a missing login, a spent rate limit or no network fail at once.
fn lookup_prs(
    root: &Path,
    owner: &str,
    repo: &str,
    asks: &[(String, String)],
) -> Result<BTreeMap<String, Pr>> {
    if asks.is_empty() {
        return Ok(BTreeMap::new());
    }
    let (query, keys) = prs_query(owner, repo, asks)?;
    let mut last = String::new();
    for attempt in 0..3 {
        if attempt > 0 {
            std::thread::sleep(Duration::from_millis(500 << attempt));
        }
        let out = run_within(
            Command::new("gh")
                .current_dir(root)
                .args(["api", "graphql", "-f", &format!("query={query}")]),
            GH_TIMEOUT,
        )
        .context("running gh")?;
        let Some(out) = out else {
            bail!("GitHub didn't answer within {}s", GH_TIMEOUT.as_secs());
        };
        if out.status.success() {
            let v: serde_json::Value = serde_json::from_slice(&out.stdout)?;
            return Ok(parse_prs(&v, &keys));
        }
        last = String::from_utf8_lossy(&out.stderr).trim().to_string();
        match gh_failure(&last) {
            GhFailure::Other => continue,
            GhFailure::RateLimited => bail!("{}", rate_limit_message(root)),
            f => bail!("{}", f.message()),
        }
    }
    bail!("{last}")
}

#[derive(Debug, PartialEq, Eq)]
enum GhFailure {
    NotLoggedIn,
    RateLimited,
    Offline,
    Other,
}

impl GhFailure {
    fn message(&self) -> &'static str {
        match self {
            Self::NotLoggedIn => "`gh` is not logged in to GitHub: run `gh auth login`",
            Self::RateLimited => "GitHub's API rate limit is used up",
            Self::Offline => "can't reach GitHub (offline?)",
            Self::Other => "gh failed",
        }
    }
}

/// What a failed `gh` call says went wrong, from its stderr.
fn gh_failure(stderr: &str) -> GhFailure {
    let s = stderr.to_lowercase();
    if s.contains("rate limit") {
        GhFailure::RateLimited
    } else if s.contains("gh auth login") || s.contains("http 401") || s.contains("bad credentials") {
        GhFailure::NotLoggedIn
    } else if [
        "no such host",
        "could not resolve",
        "network is unreachable",
        "dial tcp",
        "connection refused",
        "i/o timeout",
        "tls handshake timeout",
        "error connecting to",
    ]
    .iter()
    .any(|m| s.contains(m))
    {
        GhFailure::Offline
    } else {
        GhFailure::Other
    }
}

/// The rate limit message, with when it resets if GitHub says.
fn rate_limit_message(root: &Path) -> String {
    let base = GhFailure::RateLimited.message();
    let reset = run_within(
        Command::new("gh")
            .current_dir(root)
            .args(["api", "rate_limit", "--jq", ".resources.graphql.reset"]),
        Duration::from_secs(5),
    )
    .ok()
    .flatten()
    .filter(|o| o.status.success())
    .and_then(|o| String::from_utf8_lossy(&o.stdout).trim().parse::<u64>().ok());
    match reset {
        Some(at) => format!("{base}; it resets in {}", resets_in(at, now_unix())),
        None => base.to_string(),
    }
}

fn resets_in(at: u64, now: u64) -> String {
    let mins = at.saturating_sub(now).div_ceil(60);
    if mins <= 1 {
        "a minute".into()
    } else {
        format!("{mins} minutes")
    }
}

/// Runs `cmd` with its output captured; None when it outlives `limit`
/// (then it is killed).
fn run_within(cmd: &mut Command, limit: Duration) -> std::io::Result<Option<std::process::Output>> {
    use std::io::Read;
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    // Read both pipes while waiting: a big answer would fill one and stall gh.
    let pipe = |r: Option<Box<dyn Read + Send>>| {
        std::thread::spawn(move || {
            let mut buf = vec![];
            if let Some(mut r) = r {
                let _ = r.read_to_end(&mut buf);
            }
            buf
        })
    };
    let out = pipe(child.stdout.take().map(|p| Box::new(p) as _));
    let err = pipe(child.stderr.take().map(|p| Box::new(p) as _));
    let deadline = std::time::Instant::now() + limit;
    let status = loop {
        if let Some(st) = child.try_wait()? {
            break st;
        }
        if std::time::Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Ok(None);
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    Ok(Some(std::process::Output {
        status,
        stdout: out.join().unwrap_or_default(),
        stderr: err.join().unwrap_or_default(),
    }))
}

fn parse_prs(v: &serde_json::Value, keys: &BTreeMap<String, String>) -> BTreeMap<String, Pr> {
    let mut out = BTreeMap::new();
    let repo = &v["data"]["repository"];
    for (key, clone) in keys {
        let node = &repo[key];
        // pullRequest(number) is one object, asked for explicitly (forks count);
        // pullRequests by branch name is a newest-first list where a fork's
        // branch of the same name is someone else's work.
        let candidates: Vec<&serde_json::Value> = match node["nodes"].as_array() {
            Some(list) => list.iter().filter(|n| n["isCrossRepository"] != true).collect(),
            None if node.is_object() => vec![node],
            None => vec![],
        };
        let pr = candidates.into_iter().find_map(|n| {
            Some(Pr {
                number: n["number"].as_u64()? as u32,
                state: match n["state"].as_str()? {
                    "MERGED" => PrState::Merged,
                    "OPEN" => PrState::Open,
                    _ => PrState::Closed,
                },
                head_oid: n["headRefOid"].as_str()?.to_string(),
                title: n["title"].as_str().unwrap_or_default().to_string(),
                url: n["url"].as_str().unwrap_or_default().to_string(),
                attention: from_graphql(n),
            })
        });
        if let Some(pr) = pr {
            out.insert(clone.clone(), pr);
        }
    }
    out
}

/// Extra fields the PR lookup asks for, on each PR node.
const GRAPHQL_FIELDS: &str = "reviewDecision mergeable \
     commits(last: 1) { nodes { commit { statusCheckRollup { contexts(first: 50) { nodes { \
     __typename ... on CheckRun { name conclusion } ... on StatusContext { context state } } } } } } } \
     reviewThreads(first: 50) { nodes { isResolved } }";

/// Attention of one PR node of the GraphQL answer; None when it is not
/// open or nothing is wrong.
fn from_graphql(n: &serde_json::Value) -> Option<Attention> {
    if n["state"] != "OPEN" {
        return None;
    }
    let mut reasons = vec![];
    let contexts = n["commits"]["nodes"][0]["commit"]["statusCheckRollup"]["contexts"]["nodes"].as_array();
    let mut jobs: Vec<String> = vec![];
    for c in contexts.into_iter().flatten() {
        let failed = match c["__typename"].as_str() {
            Some("CheckRun") => matches!(
                c["conclusion"].as_str(),
                Some("FAILURE" | "TIMED_OUT" | "ACTION_REQUIRED" | "STARTUP_FAILURE")
            ),
            Some("StatusContext") => matches!(c["state"].as_str(), Some("FAILURE" | "ERROR")),
            _ => false,
        };
        let name = c["name"]
            .as_str()
            .or_else(|| c["context"].as_str())
            .unwrap_or("?");
        if failed && !jobs.iter().any(|j| j == name) {
            jobs.push(name.to_string());
        }
    }
    if !jobs.is_empty() {
        reasons.push(Reason::ChecksFailing { jobs });
    }
    if n["reviewDecision"] == "CHANGES_REQUESTED" {
        reasons.push(Reason::ChangesRequested);
    }
    let open_threads = n["reviewThreads"]["nodes"]
        .as_array()
        .map_or(0, |t| t.iter().filter(|t| t["isResolved"] == false).count()) as u32;
    if open_threads > 0 {
        reasons.push(Reason::UnresolvedThreads { count: open_threads });
    }
    if n["mergeable"] == "CONFLICTING" {
        reasons.push(Reason::Conflicts);
    }
    Attention::new(reasons)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_both_query_shapes_and_skips_forks() {
        let v = serde_json::json!({"data": {"repository": {
            "c0": {"nodes": [
                {"number": 9, "state": "OPEN", "headRefOid": "f", "title": "fork", "url": "", "isCrossRepository": true},
                {"number": 7, "state": "MERGED", "headRefOid": "abc", "title": "t", "url": "u", "isCrossRepository": false}
            ]},
            "c1": {"number": 12, "state": "CLOSED", "headRefOid": "def", "title": "x", "url": "", "isCrossRepository": false},
            "c2": {"nodes": []}
        }}});
        let keys: BTreeMap<_, _> = [("c0", "a"), ("c1", "b"), ("c2", "c")]
            .into_iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        let prs = parse_prs(&v, &keys);
        assert_eq!(prs["a"].number, 7);
        assert_eq!(prs["a"].state, PrState::Merged);
        assert_eq!(prs["b"].state, PrState::Closed);
        assert!(!prs.contains_key("c"));
    }

    #[test]
    fn one_query_for_every_branch_with_aliases() {
        let asks = [
            ("a".to_string(), "feat/x".to_string()),
            ("worktree:/w".to_string(), "pr/42".to_string()),
            ("b".to_string(), "fix \"q\"".to_string()),
        ];
        let (q, keys) = prs_query("acme", "app", &asks).unwrap();
        assert!(q.starts_with(r#"query { repository(owner: "acme", name: "app") { "#));
        assert!(q.contains(r#"c0: pullRequests(headRefName: "feat/x", first: 5"#));
        assert!(q.contains("c1: pullRequest(number: 42) {"));
        assert!(q.contains(r#"c2: pullRequests(headRefName: "fix \"q\"""#));
        assert_eq!(q.matches("repository(").count(), 1);
        assert_eq!(keys["c1"], "worktree:/w");
        assert_eq!(keys.len(), 3);
    }

    #[test]
    fn a_recorded_answer_maps_back_to_its_asks() {
        let asks = [
            ("x".to_string(), "feat/x".to_string()),
            ("y".to_string(), "pr/7".to_string()),
        ];
        let (_, keys) = prs_query("o", "r", &asks).unwrap();
        let v = serde_json::json!({"data": {"repository": {
            "c0": {"nodes": [{"number": 3, "state": "MERGED", "headRefOid": "aa", "title": "x", "url": "", "isCrossRepository": false,
                "reviewDecision": null, "mergeable": "UNKNOWN"}]},
            "c1": {"number": 7, "state": "OPEN", "headRefOid": "bb", "title": "y", "url": "", "isCrossRepository": true}
        }}});
        let prs = parse_prs(&v, &keys);
        assert_eq!((prs["x"].number, &prs["x"].state), (3, &PrState::Merged));
        assert_eq!((prs["y"].number, &prs["y"].state), (7, &PrState::Open));
    }

    #[test]
    fn gh_failures_say_what_to_do() {
        use GhFailure::*;
        let cases = [
            (
                "To get started with GitHub CLI, please run:  gh auth login",
                NotLoggedIn,
            ),
            (
                "HTTP 401: Bad credentials (https://api.github.com/graphql)",
                NotLoggedIn,
            ),
            ("GraphQL: API rate limit exceeded for user ID 1.", RateLimited),
            ("error connecting to api.github.com", Offline),
            (
                "Post \"https://api.github.com/graphql\": dial tcp: lookup api.github.com: no such host",
                Offline,
            ),
            ("HTTP 502: Bad Gateway", Other),
        ];
        for (stderr, want) in cases {
            assert_eq!(gh_failure(stderr), want, "{stderr}");
        }
        assert_eq!(resets_in(1_000 + 30, 1_000), "a minute");
        assert_eq!(resets_in(1_000 + 14 * 60 + 5, 1_000), "15 minutes");
    }

    #[test]
    fn a_slow_command_is_cut_off() {
        let t = std::time::Instant::now();
        let out = run_within(Command::new("sleep").arg("5"), Duration::from_millis(200)).unwrap();
        assert!(out.is_none());
        assert!(t.elapsed() < Duration::from_secs(2));
        let out = run_within(Command::new("echo").arg("hi"), Duration::from_secs(5))
            .unwrap()
            .unwrap();
        assert_eq!(out.stdout, b"hi\n");
    }

    fn node(extra: serde_json::Value) -> serde_json::Value {
        let mut n = json!({"number": 42, "state": "OPEN", "headRefOid": "abc123", "title": "t", "url": "u"});
        for (k, v) in extra.as_object().unwrap() {
            n[k] = v.clone();
        }
        n
    }

    #[test]
    fn classifies_checks_reviews_threads_and_conflicts() {
        let n = node(json!({
            "reviewDecision": "CHANGES_REQUESTED",
            "mergeable": "CONFLICTING",
            "commits": {"nodes": [{"commit": {"statusCheckRollup": {"contexts": {"nodes": [
                {"__typename": "CheckRun", "name": "rust-linux", "conclusion": "FAILURE"},
                {"__typename": "CheckRun", "name": "rust-linux", "conclusion": "FAILURE"},
                {"__typename": "CheckRun", "name": "lint", "conclusion": "SUCCESS"},
                {"__typename": "CheckRun", "name": "slow", "conclusion": null},
                {"__typename": "CheckRun", "name": "old", "conclusion": "CANCELLED"},
                {"__typename": "StatusContext", "context": "ci/build", "state": "ERROR"}
            ]}}}}]},
            "reviewThreads": {"nodes": [{"isResolved": false}, {"isResolved": true}, {"isResolved": false}]}
        }));
        let a = from_graphql(&n).unwrap();
        assert_eq!(
            a.reasons,
            vec![
                Reason::ChecksFailing {
                    jobs: vec!["rust-linux".into(), "ci/build".into()]
                },
                Reason::ChangesRequested,
                Reason::UnresolvedThreads { count: 2 },
                Reason::Conflicts,
            ]
        );
        assert_eq!(
            a.summary,
            "CI failing in rust-linux, ci/build; review requests changes; 2 unresolved review threads; merge conflicts"
        );
    }

    #[test]
    fn green_merged_and_old_cache_shapes_need_nothing() {
        let green = node(json!({
            "reviewDecision": "APPROVED",
            "mergeable": "MERGEABLE",
            "commits": {"nodes": [{"commit": {"statusCheckRollup": {"contexts": {"nodes": [
                {"__typename": "CheckRun", "name": "ci", "conclusion": "SUCCESS"}
            ]}}}}]},
            "reviewThreads": {"nodes": [{"isResolved": true}]}
        }));
        assert_eq!(from_graphql(&green), None);
        let mut merged = node(json!({"mergeable": "CONFLICTING"}));
        merged["state"] = json!("MERGED");
        assert_eq!(from_graphql(&merged), None);
        // No rollup yet (no CI), unknown mergeability.
        assert_eq!(
            from_graphql(&node(
                json!({"mergeable": "UNKNOWN", "commits": {"nodes": [{"commit": {"statusCheckRollup": null}}]}})
            )),
            None
        );
    }
}
