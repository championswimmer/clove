//! New releases: the latest one on GitHub, how this clove was installed, and
//! the Homebrew upgrade. One cache file (`upgrade-check.json` in the state
//! folder) serves the CLI, the TUI and the app, so they agree and GitHub is
//! asked at most every 5 minutes between them: a HEAD of the releases page
//! each time, the REST API only for a new release (or hourly, as a fallback).

use crate::events::{Event, Reporter};
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::collections::VecDeque;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// The version of the code running now (the CLI's, or the app's clove-core).
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
pub const REPO: &str = "pierre-borckmans/clove";
pub const TAP: &str = "pierre-borckmans/tap";
pub const FORMULA: &str = "pierre-borckmans/tap/clove";
pub const CASK: &str = "clove-app";
/// The desktop app's bundle id (used to relaunch it on macOS).
pub const APP_ID: &str = "dev.clove.desktop";
/// The Linux AppImage binary name installed by the `clove-app` cask.
const LINUX_APPIMAGE_NAME: &str = "clove.AppImage";
/// Automatic checks wait this long after the last one; forced ones don't.
pub const CHECK_EVERY: u64 = 300;
/// Without a new tag to fetch, the REST API is asked at most this often:
/// its unauthenticated limit is 60 requests an hour per IP, 304s included.
const API_EVERY: u64 = 3600;
/// The CLI's "new version" hint shows at most this often per version.
const HINT_EVERY: u64 = 24 * 3600;
const API: &str = "https://api.github.com/repos/pierre-borckmans/clove/releases/latest";

pub fn releases_url() -> String {
    format!("https://github.com/{REPO}/releases/latest")
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Release {
    /// Without the leading `v`.
    pub version: String,
    pub url: String,
    /// Release notes (markdown).
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub published_at: Option<String>,
}

/// What `upgrade-check.json` holds.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Cache {
    /// Unix time of the last request, answered or not.
    #[serde(default)]
    pub checked_at: u64,
    /// Unix time of the last REST API request.
    #[serde(default)]
    pub api_at: u64,
    /// GitHub's ETag for `latest`: an unchanged release costs a 304.
    #[serde(default)]
    pub etag: Option<String>,
    #[serde(default)]
    pub latest: Option<Release>,
    /// Why the last request failed; None once one succeeds.
    #[serde(default)]
    pub error: Option<String>,
    /// The last upgrade that failed, for the app to show after it relaunches.
    #[serde(default)]
    pub upgrade_error: Option<String>,
    /// Version and time the CLI last printed its hint.
    #[serde(default)]
    pub hinted: Option<(String, u64)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    /// Homebrew formula (CLI) or cask (app): `clove upgrade` handles it.
    Brew,
    /// Anything else: the user downloads the release.
    Manual,
}

/// Where this clove stands, for every surface.
#[derive(Debug, Clone, Serialize)]
pub struct Status {
    pub current: String,
    pub latest: Option<Release>,
    /// `latest` is newer than `current`.
    pub available: bool,
    pub checked_at: u64,
    pub error: Option<String>,
    pub upgrade_error: Option<String>,
    /// How the CLI on PATH was installed.
    pub cli: Source,
    pub cli_path: Option<PathBuf>,
}

fn cache_path() -> PathBuf {
    crate::state_home().join("upgrade-check.json")
}

pub fn load_cache(path: &Path) -> Cache {
    std::fs::read(path)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

fn save_cache(path: &Path, c: &Cache) -> Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    crate::util::write_atomic(path, &serde_json::to_vec_pretty(c)?)
}

/// The last known answer, without asking GitHub.
pub fn status() -> Status {
    status_of(&load_cache(&cache_path()), VERSION)
}

fn status_of(c: &Cache, current: &str) -> Status {
    let (cli, cli_path) = cli_source();
    Status {
        current: current.to_string(),
        available: c.latest.as_ref().is_some_and(|l| newer(&l.version, current)),
        latest: c.latest.clone(),
        checked_at: c.checked_at,
        error: c.error.clone(),
        upgrade_error: c.upgrade_error.clone(),
        cli,
        cli_path,
    }
}

/// Asks GitHub for the latest release, unless someone did in the last
/// `CHECK_EVERY`. `force` asks anyway, and lifts the REST API's hourly limit. A failed request is recorded in the status, not
/// returned as an error, so callers keep the last known release.
pub fn check(force: bool) -> Status {
    let path = cache_path();
    let ask = if force { Ask::Now } else { Ask::IfStale };
    let c = check_at(&path, crate::util::now_unix(), ask, &curl_head, &curl_latest);
    status_of(&c, VERSION)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Ask {
    /// Only when the cache is stale.
    IfStale,
    /// Now, the caller already found it stale; the API keeps its hourly limit.
    Due,
    /// Now, the API included.
    Now,
}

/// Whether an automatic check is due.
pub fn stale() -> bool {
    is_stale(&load_cache(&cache_path()), crate::util::now_unix())
}

fn is_stale(c: &Cache, now: u64) -> bool {
    // Never checked, or a clock that went backwards, counts as stale too.
    c.checked_at == 0 || now < c.checked_at || now - c.checked_at >= CHECK_EVERY
}

/// One HTTP answer: status code, ETag, Location, body.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Response {
    pub code: u16,
    pub etag: Option<String>,
    pub location: Option<String>,
    pub body: String,
}

type Head<'a> = &'a dyn Fn() -> Result<Response>;
type Fetch<'a> = &'a dyn Fn(Option<&str>) -> Result<Response>;

fn check_at(path: &Path, now: u64, ask: Ask, head: Head, fetch: Fetch) -> Cache {
    let mut c = load_cache(path);
    if ask == Ask::IfStale && !is_stale(&c, now) {
        return c;
    }
    c.checked_at = now;
    let api_due = ask == Ask::Now || c.api_at == 0 || now < c.api_at || now - c.api_at >= API_EVERY;
    match head().and_then(|r| latest_tag(&r)) {
        Ok(version) => match c.latest.as_ref().filter(|l| l.version == version) {
            None => {
                ask_api(&mut c, now, fetch);
                // The API can lag the page, or fail: show the tag meanwhile;
                // its empty notes get the API asked again, hourly.
                if c.latest.as_ref().is_none_or(|l| l.version != version) {
                    c.latest = Some(Release {
                        url: format!("https://github.com/{REPO}/releases/tag/v{version}"),
                        version,
                        notes: String::new(),
                        published_at: None,
                    });
                }
            }
            Some(l) if l.notes.is_empty() && api_due => ask_api(&mut c, now, fetch),
            Some(_) => c.error = None,
        },
        Err(_) if api_due => ask_api(&mut c, now, fetch),
        // The last API answer's error, if any, still stands.
        Err(_) => {}
    }
    let _ = save_cache(path, &c);
    c
}

fn ask_api(c: &mut Cache, now: u64, fetch: Fetch) {
    // Without a release to fall back on, a 304 would leave nothing to show.
    let etag = c.latest.as_ref().and(c.etag.clone());
    c.api_at = now;
    match fetch(etag.as_deref()) {
        Ok(r) if r.code == 304 => c.error = None,
        Ok(r) if r.code == 200 => match parse_release(&r.body) {
            Ok(rel) => {
                c.latest = Some(rel);
                c.etag = r.etag;
                c.error = None;
            }
            Err(e) => c.error = Some(format!("{e:#}")),
        },
        Ok(r) => c.error = Some(format!("GitHub answered {}", r.code)),
        Err(e) => c.error = Some(format!("{e:#}")),
    }
}

/// The version `releases/latest` redirects to.
fn latest_tag(r: &Response) -> Result<String> {
    let loc = r
        .location
        .as_deref()
        .filter(|_| (300..400).contains(&r.code))
        .with_context(|| format!("github.com answered {} without a redirect", r.code))?;
    tag_of(loc).with_context(|| format!("no release tag in {loc}"))
}

/// `0.1.32` from `https://github.com/<repo>/releases/tag/v0.1.32`.
fn tag_of(location: &str) -> Option<String> {
    let path = location.split(['?', '#']).next()?.trim_end_matches('/');
    let (_, tag) = path.rsplit_once("/releases/tag/")?;
    let version = tag.trim_start_matches('v');
    (!version.contains('/') && parse_version(version).is_some()).then(|| version.to_string())
}

/// No redirect following: the Location is the answer. github.com's pages
/// aren't under the REST API's unauthenticated limit.
fn curl_head() -> Result<Response> {
    let mut cmd = Command::new("curl");
    cmd.args(["-sS", "-I", "--max-time", "10"])
        .args(["-H", "User-Agent: clove-update-check"])
        .arg(releases_url());
    let out = crate::util::output(cmd.stdin(Stdio::null()))?;
    parse_response(&String::from_utf8_lossy(&out.stdout))
}

fn parse_release(body: &str) -> Result<Release> {
    let v: serde_json::Value = serde_json::from_str(body).context("release JSON")?;
    let tag = v["tag_name"].as_str().context("release without a tag")?;
    let version = tag.trim_start_matches('v').to_string();
    parse_version(&version).with_context(|| format!("not a version: {tag}"))?;
    Ok(Release {
        url: v["html_url"]
            .as_str()
            .map(str::to_string)
            .unwrap_or_else(|| format!("https://github.com/{REPO}/releases/tag/{tag}")),
        notes: v["body"].as_str().unwrap_or_default().to_string(),
        published_at: v["published_at"].as_str().map(str::to_string),
        version,
    })
}

/// `curl`, like most machines have: clove carries no HTTP client.
fn curl_latest(etag: Option<&str>) -> Result<Response> {
    let mut cmd = Command::new("curl");
    cmd.args(["-sS", "-L", "--max-time", "10", "-D", "-"])
        .args(["-H", "Accept: application/vnd.github+json"])
        .args(["-H", "User-Agent: clove-update-check"]);
    if let Some(e) = etag {
        cmd.arg("-H").arg(format!("If-None-Match: {e}"));
    }
    let out = crate::util::output(cmd.arg(API).stdin(Stdio::null()))?;
    parse_response(&String::from_utf8_lossy(&out.stdout))
}

/// Splits `curl -D -` (or `-I`) output into the last response's status,
/// ETag, Location and body (redirects print one header block each).
pub fn parse_response(raw: &str) -> Result<Response> {
    let mut rest = raw;
    loop {
        let (head, body) = rest
            .split_once("\r\n\r\n")
            .or_else(|| rest.split_once("\n\n"))
            .unwrap_or((rest, ""));
        if body.starts_with("HTTP/") {
            rest = body;
            continue;
        }
        let code = head
            .lines()
            .next()
            .and_then(|l| l.split_whitespace().nth(1))
            .and_then(|c| c.parse().ok())
            .context("no HTTP status in the answer")?;
        let header = |name: &str| {
            head.lines().skip(1).find_map(|l| {
                let (k, v) = l.split_once(':')?;
                k.trim().eq_ignore_ascii_case(name).then(|| v.trim().to_string())
            })
        };
        return Ok(Response {
            code,
            etag: header("etag"),
            location: header("location"),
            body: body.to_string(),
        });
    }
}

// ---- versions -------------------------------------------------------------

/// (major, minor, patch, pre-release) of `1.2.3` or `v1.2.3-rc.1`.
fn parse_version(v: &str) -> Option<(u64, u64, u64, Option<&str>)> {
    let v = v.trim().trim_start_matches('v');
    let v = v.split('+').next()?;
    let (core, pre) = match v.split_once('-') {
        Some((c, p)) => (c, Some(p)),
        None => (v, None),
    };
    let mut n = core.split('.').map(|p| p.parse::<u64>().ok());
    let out = (n.next()??, n.next()??, n.next()??, pre);
    n.next().is_none().then_some(out)
}

/// Semver order; a pre-release comes before its release. Unparsable
/// versions compare equal, so they never offer an upgrade.
pub fn compare(a: &str, b: &str) -> Ordering {
    let (Some(a), Some(b)) = (parse_version(a), parse_version(b)) else {
        return Ordering::Equal;
    };
    (a.0, a.1, a.2)
        .cmp(&(b.0, b.1, b.2))
        .then_with(|| match (a.3, b.3) {
            (None, None) => Ordering::Equal,
            (None, Some(_)) => Ordering::Greater,
            (Some(_), None) => Ordering::Less,
            (Some(x), Some(y)) => compare_pre(x, y),
        })
}

fn compare_pre(a: &str, b: &str) -> Ordering {
    let mut a = a.split('.');
    let mut b = b.split('.');
    loop {
        return match (a.next(), b.next()) {
            (None, None) => Ordering::Equal,
            (None, Some(_)) => Ordering::Less,
            (Some(_), None) => Ordering::Greater,
            (Some(x), Some(y)) => {
                let o = match (x.parse::<u64>(), y.parse::<u64>()) {
                    (Ok(x), Ok(y)) => x.cmp(&y),
                    (Ok(_), Err(_)) => Ordering::Less,
                    (Err(_), Ok(_)) => Ordering::Greater,
                    _ => x.cmp(y),
                };
                if o == Ordering::Equal {
                    continue;
                }
                o
            }
        };
    }
}

/// `latest` is a newer version than `current`.
pub fn newer(latest: &str, current: &str) -> bool {
    compare(latest, current) == Ordering::Greater
}

// ---- the CLI's hint -----------------------------------------------------------

/// The one-line hint to print after a command, from the cache only: Some at
/// most once a day per version. Starts a background check when the cache is
/// stale, for the next command to show.
pub fn hint() -> Option<String> {
    let path = cache_path();
    let mut c = load_cache(&path);
    let now = crate::util::now_unix();
    if is_stale(&c, now) {
        // Marked checked first, so commands meanwhile don't start more.
        c.checked_at = now;
        if save_cache(&path, &c).is_ok() {
            spawn_background_check();
        }
    }
    let v = c.latest.as_ref().map(|l| l.version.clone())?;
    if !newer(&v, VERSION) {
        return None;
    }
    if c.hinted
        .as_ref()
        .is_some_and(|(hv, at)| *hv == v && now.saturating_sub(*at) < HINT_EVERY)
    {
        return None;
    }
    c.hinted = Some((v.clone(), now));
    let _ = save_cache(&path, &c);
    Some(v)
}

/// `clove upgrade --check --background`, detached, so no command waits on
/// the network.
fn spawn_background_check() {
    let Ok(exe) = std::env::current_exe() else { return };
    if exe.file_name().is_none_or(|n| n != "clove") {
        return;
    }
    use std::os::unix::process::CommandExt;
    let _ = Command::new(exe)
        .args(["upgrade", "--check", "--background"])
        .env("CLOVE_NO_UPDATE_CHECK", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn();
}

/// The detached check: due, since `hint` already marked the cache checked.
pub fn background_check() {
    let path = cache_path();
    check_at(&path, crate::util::now_unix(), Ask::Due, &curl_head, &curl_latest);
}

// ---- install source -----------------------------------------------------------

fn brew_bin() -> Option<PathBuf> {
    // Dev and demo runs never run brew.
    if crate::service::disabled() {
        return None;
    }
    crate::util::which("brew").or_else(|| {
        [
            "/opt/homebrew/bin/brew",
            "/usr/local/bin/brew",
            "/home/linuxbrew/.linuxbrew/bin/brew",
        ]
        .map(PathBuf::from)
        .into_iter()
        .find(|p| p.is_file())
    })
}

/// `brew --prefix`, asked once per process.
pub fn brew_prefix() -> Option<PathBuf> {
    static PREFIX: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();
    PREFIX
        .get_or_init(|| {
            if crate::service::disabled() {
                return None;
            }
            if let Some(p) = std::env::var_os("HOMEBREW_PREFIX").map(PathBuf::from)
                && p.is_dir()
            {
                return Some(p);
            }
            let out = crate::util::run(Command::new(brew_bin()?).arg("--prefix")).ok()?;
            (!out.is_empty()).then(|| PathBuf::from(out))
        })
        .clone()
}

/// A binary that resolves into `<prefix>/Cellar/clove/` came from the formula.
pub fn from_formula(exe: &Path, prefix: &Path) -> bool {
    let real = exe.canonicalize().unwrap_or_else(|_| exe.to_path_buf());
    let cellar = prefix.join("Cellar/clove");
    let cellar = cellar.canonicalize().unwrap_or(cellar);
    real.starts_with(cellar)
}

/// How the clove on PATH (this one, from the CLI) was installed, and where it is.
pub fn cli_source() -> (Source, Option<PathBuf>) {
    let Ok(exe) = crate::service::cli_exe() else {
        return (Source::Manual, None);
    };
    let brew = brew_prefix().is_some_and(|p| from_formula(&exe, &p));
    (if brew { Source::Brew } else { Source::Manual }, Some(exe))
}

fn expand_tilde(raw: &str, home: &Path) -> PathBuf {
    if raw == "~" {
        return home.to_path_buf();
    }
    if let Some(rest) = raw.strip_prefix("~/") {
        return home.join(rest);
    }
    PathBuf::from(raw)
}

fn linux_appimage_path_in(prefix: &Path, home: &Path) -> PathBuf {
    let config_path = prefix.join("Caskroom").join(CASK).join(".metadata/config.json");
    let dir = std::fs::read(&config_path)
        .ok()
        .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
        .and_then(|v| {
            ["explicit", "env", "default"]
                .into_iter()
                .find_map(|k| v.get(k)?.get("appimagedir")?.as_str().filter(|s| !s.is_empty()))
                .map(|raw| expand_tilde(raw, home))
        })
        .unwrap_or_else(|| home.join("Applications"));
    dir.join(LINUX_APPIMAGE_NAME)
}

/// Path where the `clove-app` cask installs the Linux AppImage.
fn linux_appimage_path() -> Option<PathBuf> {
    Some(linux_appimage_path_in(&brew_prefix()?, &crate::util::home()))
}

fn installed_cask_version_in(prefix: &Path) -> Option<String> {
    let entries = std::fs::read_dir(prefix.join("Caskroom").join(CASK)).ok()?;
    let mut best: Option<String> = None;
    for entry in entries.flatten() {
        if !entry.path().is_dir() {
            continue;
        }
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        if name.starts_with('.') || parse_version(name).is_none() {
            continue;
        }
        if best
            .as_ref()
            .is_none_or(|b| compare(name, b) == Ordering::Greater)
        {
            best = Some(name.to_string());
        }
    }
    best
}

/// Highest installed version directory under `<prefix>/Caskroom/clove-app/`.
pub fn installed_cask_version() -> Option<String> {
    installed_cask_version_in(&brew_prefix()?)
}

fn app_from_cask_in(prefix: &Path, home: &Path, appimage_env: Option<&Path>, is_macos: bool) -> bool {
    if !prefix.join("Caskroom").join(CASK).is_dir() {
        return false;
    }
    if is_macos {
        return true;
    }
    let Some(running) = appimage_env else {
        return false;
    };
    let expected = linux_appimage_path_in(prefix, home);
    let running_real = running.canonicalize().unwrap_or_else(|_| running.to_path_buf());
    let expected_real = expected.canonicalize().unwrap_or(expected);
    running_real == expected_real
}

/// Whether the app came from the `clove-app` cask (its Caskroom folder is
/// there; `brew list --cask` says the same, slower).
pub fn app_from_cask() -> bool {
    let Some(prefix) = brew_prefix() else {
        return false;
    };
    let running = std::env::var_os("APPIMAGE").map(PathBuf::from);
    app_from_cask_in(
        &prefix,
        &crate::util::home(),
        running.as_deref(),
        cfg!(target_os = "macos"),
    )
}

/// What `clove --version` of the CLI on PATH says: it may differ from the
/// running code after an upgrade, or next to an app.
pub fn cli_version() -> Option<String> {
    let exe = crate::service::cli_exe().ok()?;
    let out = crate::util::run(
        Command::new(exe)
            .arg("--version")
            .env("CLOVE_NO_UPDATE_CHECK", "1"),
    )
    .ok()?;
    out.split_whitespace()
        .last()
        .filter(|v| parse_version(v).is_some())
        .map(str::to_string)
}

// ---- upgrade -----------------------------------------------------------------

#[derive(Debug, Clone, Default)]
pub struct UpgradeOptions {
    /// The app's pid: wait for it to quit before replacing it, then open it again.
    pub relaunch_app: Option<u32>,
    /// Only the app: the CLI side already ran, in the app ([`upgrade_cli`]).
    pub app_only: bool,
}

/// Which steps a run takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    All,
    /// Tap, formula and service; the app is only looked at.
    Cli,
    /// The cask alone.
    App,
}

#[derive(Debug, Clone, Serialize)]
pub struct Upgraded {
    pub from: String,
    /// The CLI's version afterwards.
    pub to: Option<String>,
    pub app: bool,
    /// The newer release whose app the tap doesn't have yet (still
    /// publishing/notarizing), when that left the app behind.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app_pending: Option<String>,
    /// After [`upgrade_cli`]: the app version the tap has, newer than the
    /// installed one, so the app should quit for it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app_ready: Option<String>,
}

/// Upgrades the Homebrew installs: refreshes our tap only (not every tap,
/// which `brew update` would), upgrades the formula, restarts the service
/// on the new binary, then the cask when installed. Manual installs get the
/// download page in the error.
pub fn upgrade(r: &dyn Reporter, opts: &UpgradeOptions) -> Result<Upgraded> {
    // The app quits right after starting us; its bundle must not be replaced
    // while it runs.
    let app_quit = opts
        .relaunch_app
        .map(|pid| wait_for_exit(pid, Duration::from_secs(60)));
    let phase = if opts.app_only { Phase::App } else { Phase::All };
    let res = upgrade_inner(r, app_quit, phase);
    let path = cache_path();
    let mut c = load_cache(&path);
    c.upgrade_error = match &res {
        Err(e) => Some(format!("{e:#}")),
        // Shown by the relaunched app, which is still the old one.
        Ok(u) => u.app_pending.as_ref().map(|v| {
            format!(
                "the CLI is upgraded; the app's v{v} isn't in the tap yet (the release is still publishing it): update again later"
            )
        }),
    };
    let _ = save_cache(&path, &c);
    if app_quit.is_some() {
        // Even after a failure: the old app opens and shows what went wrong.
        relaunch_app(r);
    }
    res
}

/// The CLI side of an upgrade, run by the app while it stays open: tap,
/// formula, service. Says whether the tap has a newer app (`app_ready`),
/// which the app then quits for (`upgrade --app-only --relaunch-app`).
pub fn upgrade_cli(r: &dyn Reporter) -> Result<Upgraded> {
    upgrade_inner(r, None, Phase::Cli)
}

/// `app_quit`: None from a terminal; from the app, whether it quit in time.
fn upgrade_inner(r: &dyn Reporter, app_quit: Option<bool>, phase: Phase) -> Result<Upgraded> {
    if crate::service::disabled() {
        bail!("CLOVE_NO_SERVICE is set: upgrades are off in this run");
    }
    let (source, exe) = cli_source();
    let latest = check(true);
    if source == Source::Manual {
        let at = exe.map(|p| format!(" ({})", p.display())).unwrap_or_default();
        let what = latest
            .latest
            .as_ref()
            .filter(|_| latest.available)
            .map(|l| format!("v{} from {}", l.version, l.url))
            .unwrap_or_else(|| format!("it from {}", releases_url()));
        bail!("clove wasn't installed with Homebrew{at}: download {what}");
    }
    let brew = brew_bin().context("brew not found")?;
    if let Some(e) = &latest.error {
        r.event(Event::Warn {
            message: format!("couldn't ask GitHub for the latest release ({e}); upgrading anyway"),
        });
    }
    let mut timings = vec![];
    let tap = crate::util::run(Command::new(&brew).args(["--repository", TAP]))
        .map(PathBuf::from)
        .ok()
        .filter(|p| p.join(".git").exists());
    let auto_update = match &tap {
        // The app's own run updated it moments ago.
        _ if phase == Phase::App => false,
        Some(dir) => {
            crate::events::timed(r, &mut timings, "update tap", || {
                stream(
                    r,
                    "update tap",
                    Command::new(crate::git::bin())
                        .arg("-C")
                        .arg(dir)
                        .args(["pull", "--ff-only"]),
                )
            })?;
            false
        }
        None => {
            r.event(Event::Skip {
                step: "update tap".into(),
                reason: format!("{TAP} isn't a git checkout; brew updates itself"),
            });
            true
        }
    };
    let brew_cmd = |args: &[&str]| {
        let mut c = Command::new(&brew);
        c.args(args);
        if !auto_update {
            c.env("HOMEBREW_NO_AUTO_UPDATE", "1");
        }
        crate::util::scrub_appimage_env(&mut c);
        c
    };
    if phase != Phase::App {
        crate::events::timed(r, &mut timings, "upgrade clove", || {
            stream(r, "upgrade clove", &mut brew_cmd(&["upgrade", FORMULA]))
        })?;
        if crate::service::installed().iter().all(|(_, on)| *on) {
            crate::events::timed(r, &mut timings, "restart service", || {
                crate::service::sync().map(|_| ())
            })?;
        }
    }
    let mut app = false;
    let cask = brew_prefix().is_some_and(|p| p.join("Caskroom").join(CASK).is_dir())
        && brew_cmd(&["list", "--cask", CASK])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success());
    let mut app_ready = None;
    if cask && phase == Phase::Cli {
        app_ready = cask_update(&mut brew_cmd(&["info", "--cask", "--json=v2", CASK]));
    } else if cask {
        if app_quit == Some(false) {
            bail!("the app didn't quit, so it wasn't upgraded: quit it and run clove upgrade");
        }
        if app_quit.is_none() && app_running() {
            r.event(Event::Skip {
                step: "upgrade app".into(),
                reason: "the app is open: update it from its menu (Check for Updates…)".into(),
            });
        } else {
            crate::events::timed(r, &mut timings, "upgrade app", || {
                stream(r, "upgrade app", &mut brew_cmd(&["upgrade", "--cask", CASK]))
            })?;
            app = true;
        }
    }
    // The formula lands minutes after a release, the cask only once the app
    // artifacts are built and notarized: say so rather than claim it's up to date.
    // A newer app already in the tap isn't pending: the app quits for it.
    let app_pending = (cask && app_ready.is_none())
        .then(|| {
            let have = crate::util::run(&mut brew_cmd(&["list", "--cask", "--versions", CASK])).ok()?;
            let have = have.split_whitespace().nth(1)?.to_string();
            let want = latest.latest.as_ref()?.version.clone();
            newer(&want, &have).then_some(want)
        })
        .flatten();
    if let Some(v) = &app_pending {
        app = false;
        r.event(Event::Warn {
            message: format!(
                "the app's v{v} isn't in the tap yet (the release is still publishing it): update again later"
            ),
        });
    }
    Ok(Upgraded {
        from: VERSION.to_string(),
        to: cli_version(),
        app,
        app_pending,
        app_ready,
    })
}

/// The cask's version in the tap when it is newer than the installed app.
fn cask_update(cmd: &mut Command) -> Option<String> {
    let raw = crate::util::run(cmd).ok()?;
    cask_outdated(&raw)
}

fn cask_outdated(raw: &str) -> Option<String> {
    let v: serde_json::Value = serde_json::from_str(raw).ok()?;
    let c = v.get("casks")?.get(0)?;
    let want = c.get("version")?.as_str()?;
    let have = c.get("installed")?.as_str()?;
    newer(want, have).then(|| want.to_string())
}

/// Runs a command, its output lines as events of `step`; the error carries
/// the last lines.
fn stream(r: &dyn Reporter, step: &str, cmd: &mut Command) -> Result<()> {
    crate::util::scrub_appimage_env(cmd);
    let desc = crate::util::describe(cmd);
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .with_context(|| format!("running {desc}"))?;
    let tail = Mutex::new(VecDeque::<String>::new());
    let streams: [Box<dyn std::io::Read + Send>; 2] = [
        Box::new(child.stdout.take().expect("piped")),
        Box::new(child.stderr.take().expect("piped")),
    ];
    std::thread::scope(|s| {
        for out in streams {
            let tail = &tail;
            s.spawn(move || {
                for line in BufReader::new(out).lines().map_while(Result::ok) {
                    {
                        let mut t = tail.lock().unwrap_or_else(|e| e.into_inner());
                        t.push_back(line.clone());
                        if t.len() > 8 {
                            t.pop_front();
                        }
                    }
                    r.event(Event::Output {
                        step: step.to_string(),
                        line,
                    });
                }
            });
        }
    });
    let status = child.wait()?;
    if !status.success() {
        let t = tail.lock().unwrap_or_else(|e| e.into_inner());
        let last: Vec<&str> = t.iter().map(String::as_str).collect();
        bail!("{desc} failed ({status})\n{}", last.join("\n"));
    }
    Ok(())
}

fn alive(pid: u32) -> bool {
    // SAFETY: signal 0 only checks that the process exists.
    unsafe { libc::kill(pid as libc::pid_t, 0) == 0 }
}

/// Waits up to `limit` for `pid` to exit. True once it has.
fn wait_for_exit(pid: u32, limit: Duration) -> bool {
    let start = Instant::now();
    while alive(pid) {
        if start.elapsed() >= limit {
            return false;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    true
}

fn is_linux_app_cmdline(cmdline: &[u8], appimage: Option<&Path>) -> bool {
    let mut args = cmdline
        .split(|&b| b == 0)
        .filter(|s| !s.is_empty())
        .map(String::from_utf8_lossy);
    let Some(argv0) = args.next() else {
        return false;
    };
    let is_desktop_bin = |s: &str| s == "clove-desktop" || s.ends_with("/clove-desktop");
    let is_appimage_arg = |s: &str| {
        s == LINUX_APPIMAGE_NAME
            || s.ends_with("/clove.AppImage")
            || appimage.is_some_and(|p| Path::new(s) == p)
    };
    is_desktop_bin(&argv0) || is_appimage_arg(&argv0)
}

/// Whether the desktop app is currently running (macOS `clove.app` or Linux AppImage).
fn app_running() -> bool {
    if cfg!(target_os = "macos") {
        Command::new("pgrep")
            .args(["-f", "clove.app/Contents/MacOS/"])
            .stdout(Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
    } else if cfg!(target_os = "linux") {
        let appimage = linux_appimage_path();
        let self_pid = std::process::id();
        let Ok(entries) = std::fs::read_dir("/proc") else {
            return false;
        };
        entries.flatten().any(|entry| {
            let Some(pid) = entry.file_name().to_str().and_then(|s| s.parse::<u32>().ok()) else {
                return false;
            };
            if pid == self_pid {
                return false;
            }
            std::fs::read(entry.path().join("cmdline"))
                .is_ok_and(|bytes| is_linux_app_cmdline(&bytes, appimage.as_deref()))
        })
    } else {
        false
    }
}

fn relaunch_app(r: &dyn Reporter) {
    let ok = if cfg!(target_os = "macos") {
        Command::new("open")
            .args(["-b", APP_ID])
            .status()
            .is_ok_and(|s| s.success())
            || Command::new("open")
                .args(["-a", "clove"])
                .status()
                .is_ok_and(|s| s.success())
    } else if cfg!(target_os = "linux") {
        use std::os::unix::process::CommandExt;
        linux_appimage_path().filter(|p| p.is_file()).is_some_and(|p| {
            let mut cmd = Command::new(p);
            cmd.stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null());
            crate::util::scrub_appimage_env(&mut cmd);
            cmd.process_group(0).spawn().is_ok()
        })
    } else {
        return;
    };
    if !ok {
        r.event(Event::Warn {
            message: "couldn't open the app again; start it yourself".into(),
        });
    }
}

/// Forgets a failed upgrade once the app has shown it.
pub fn clear_upgrade_error() -> Result<()> {
    let path = cache_path();
    let mut c = load_cache(&path);
    if c.upgrade_error.take().is_some() {
        save_cache(&path, &c)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    #[test]
    fn a_newer_cask_in_the_tap_is_ready() {
        let info = |v: &str, have: &str| {
            format!(
                r#"{{"formulae":[],"casks":[{{"token":"clove-app","version":"{v}","installed":"{have}","outdated":false}}]}}"#
            )
        };
        assert_eq!(cask_outdated(&info("0.1.31", "0.1.30")), Some("0.1.31".into()));
        assert_eq!(cask_outdated(&info("0.1.30", "0.1.30")), None);
        assert_eq!(
            cask_outdated(&info("0.1.30", "0.1.31")),
            None,
            "a newer app by hand"
        );
        assert_eq!(
            cask_outdated(r#"{"casks":[{"version":"0.1.31","installed":null}]}"#),
            None
        );
        assert_eq!(cask_outdated("not json"), None);
    }

    #[test]
    fn versions_order_like_semver() {
        assert!(newer("0.1.23", "0.1.22"));
        assert!(newer("v0.2.0", "0.1.99"));
        assert!(newer("1.0.0", "0.99.99"));
        assert!(!newer("0.1.22", "0.1.22"));
        assert!(!newer("0.1.21", "0.1.22"));
        // A release beats its pre-releases; pre-releases order by fields.
        assert!(newer("0.2.0", "0.2.0-rc.1"));
        assert!(!newer("0.2.0-rc.1", "0.2.0"));
        assert!(newer("0.2.0-rc.10", "0.2.0-rc.2"));
        assert!(newer("0.2.0-rc.1", "0.2.0-beta.3"));
        assert!(newer("0.2.0-rc.1.1", "0.2.0-rc.1"));
        // Build metadata is ignored; junk never offers an upgrade.
        assert_eq!(compare("1.0.0+abc", "1.0.0"), Ordering::Equal);
        assert!(!newer("latest", "0.1.0"));
        assert!(!newer("1.2", "0.1.0"));
    }

    fn release_json(tag: &str) -> String {
        serde_json::json!({
            "tag_name": tag,
            "html_url": format!("https://github.com/{REPO}/releases/tag/{tag}"),
            "body": "## What's new\n- faster",
            "published_at": "2026-11-20T10:00:00Z",
        })
        .to_string()
    }

    fn ok(tag: &str, etag: &str) -> Response {
        Response {
            code: 200,
            etag: Some(etag.into()),
            body: release_json(tag),
            ..Default::default()
        }
    }

    fn not_modified() -> Response {
        Response {
            code: 304,
            ..Default::default()
        }
    }

    fn redirect(tag: &str) -> Result<Response> {
        Ok(Response {
            code: 302,
            location: Some(format!("https://github.com/{REPO}/releases/tag/{tag}")),
            ..Default::default()
        })
    }

    /// Answers API requests in order and records the ETag each one sent.
    struct Api {
        sent: RefCell<Vec<Option<String>>>,
        answers: RefCell<VecDeque<Result<Response>>>,
    }

    impl Api {
        fn new(answers: Vec<Result<Response>>) -> Self {
            Api {
                sent: RefCell::default(),
                answers: RefCell::new(answers.into()),
            }
        }
        fn fetch(&self, etag: Option<&str>) -> Result<Response> {
            self.sent.borrow_mut().push(etag.map(str::to_string));
            self.answers
                .borrow_mut()
                .pop_front()
                .expect("an unexpected API request")
        }
        fn calls(&self) -> usize {
            self.sent.borrow().len()
        }
    }

    #[test]
    fn reads_the_tag_from_the_latest_redirect() {
        let at = |tag: &str| format!("https://github.com/{REPO}/releases/tag/{tag}");
        assert_eq!(tag_of(&at("v0.1.32")).as_deref(), Some("0.1.32"));
        assert_eq!(tag_of(&at("0.1.32")).as_deref(), Some("0.1.32"));
        assert_eq!(tag_of(&at("v0.2.0-rc.1")).as_deref(), Some("0.2.0-rc.1"));
        assert_eq!(tag_of(&(at("v1.0.0") + "/?x=1")).as_deref(), Some("1.0.0"));
        assert_eq!(tag_of(&at("nightly")), None);
        assert_eq!(tag_of(&at("v1.0.0-rc/extra")), None);
        assert_eq!(tag_of(&format!("https://github.com/{REPO}/releases")), None);
        assert_eq!(tag_of("garbage"), None);
        // GitHub's answer as `curl -I` prints it.
        let raw = format!("HTTP/2 302 \r\ndate: x\r\nlocation: {}\r\n\r\n", at("v0.1.32"));
        let r = parse_response(&raw).unwrap();
        assert_eq!(latest_tag(&r).unwrap(), "0.1.32");
        // A page instead of a redirect isn't a tag.
        let page = Response {
            code: 200,
            location: Some(at("v0.1.32")),
            ..Default::default()
        };
        assert!(latest_tag(&page).is_err());
        assert!(
            latest_tag(&Response {
                code: 302,
                ..Default::default()
            })
            .is_err()
        );
    }

    #[test]
    fn the_api_is_asked_only_for_a_new_tag() {
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("upgrade-check.json");
        let heads = RefCell::new(0);
        let tag = RefCell::new("v0.2.0");
        let head = || {
            *heads.borrow_mut() += 1;
            redirect(*tag.borrow())
        };
        let api = Api::new(vec![Ok(ok("v0.2.0", "\"e1\"")), Ok(ok("v0.3.0", "\"e2\""))]);
        let fetch = |e: Option<&str>| api.fetch(e);

        let c = check_at(&path, 1000, Ask::IfStale, &head, &fetch);
        assert_eq!(c.latest.as_ref().unwrap().notes, "## What's new\n- faster");
        assert_eq!(api.calls(), 1);
        // Fresh: from the cache, nothing asked.
        check_at(&path, 1000 + CHECK_EVERY - 1, Ask::IfStale, &head, &fetch);
        assert_eq!(*heads.borrow(), 1);
        // Due, same tag: a HEAD only, for hours.
        for i in 1..=24 {
            let c = check_at(&path, 1000 + i * CHECK_EVERY, Ask::IfStale, &head, &fetch);
            assert_eq!(c.checked_at, 1000 + i * CHECK_EVERY);
            assert_eq!(c.latest.as_ref().unwrap().version, "0.2.0");
        }
        assert_eq!((*heads.borrow(), api.calls()), (25, 1));
        // A new tag: one API request, with the ETag.
        *tag.borrow_mut() = "v0.3.0";
        let c = check_at(&path, 1000 + 25 * CHECK_EVERY, Ask::IfStale, &head, &fetch);
        assert_eq!(api.sent.borrow()[1].as_deref(), Some("\"e1\""));
        assert_eq!(c.latest.as_ref().unwrap().version, "0.3.0");
        assert_eq!(load_cache(&path).etag.as_deref(), Some("\"e2\""));
        assert!(status_of(&c, "0.2.5").available);
        assert!(!status_of(&c, "0.3.0").available);
    }

    #[test]
    fn a_new_tag_shows_even_when_the_api_fails() {
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("upgrade-check.json");
        let api = Api::new(vec![
            Ok(ok("v1.0.0", "\"e1\"")),
            Ok(Response {
                code: 403,
                ..Default::default()
            }),
            // Lagging behind the page.
            Ok(not_modified()),
            Ok(ok("v1.1.0", "\"e2\"")),
        ]);
        let fetch = |e: Option<&str>| api.fetch(e);
        check_at(&path, 10, Ask::IfStale, &|| redirect("v1.0.0"), &fetch);
        let head = || redirect("v1.1.0");
        let c = check_at(&path, 10 + CHECK_EVERY, Ask::IfStale, &head, &fetch);
        assert_eq!(c.error.as_deref(), Some("GitHub answered 403"));
        let l = c.latest.unwrap();
        assert_eq!((l.version.as_str(), l.notes.as_str()), ("1.1.0", ""));
        assert_eq!(l.url, format!("https://github.com/{REPO}/releases/tag/v1.1.0"));
        // Missing notes wait for the API's hourly turn.
        let t = 10 + CHECK_EVERY;
        check_at(&path, t + CHECK_EVERY, Ask::IfStale, &head, &fetch);
        assert_eq!(api.calls(), 2);
        let c = check_at(&path, t + API_EVERY, Ask::IfStale, &head, &fetch);
        assert_eq!(api.calls(), 3);
        assert_eq!(c.latest.unwrap().version, "1.1.0", "a 304 keeps the tag");
        let c = check_at(&path, t + 2 * API_EVERY, Ask::IfStale, &head, &fetch);
        assert_eq!(api.sent.borrow()[3].as_deref(), Some("\"e1\""));
        assert_eq!(c.latest.unwrap().notes, "## What's new\n- faster");
        assert_eq!(c.error, None);
    }

    #[test]
    fn without_the_redirect_the_api_is_asked_hourly() {
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("upgrade-check.json");
        let api = Api::new(vec![
            Ok(ok("v1.0.0", "\"e1\"")),
            Err(anyhow::anyhow!("offline")),
            Ok(not_modified()),
        ]);
        let fetch = |e: Option<&str>| api.fetch(e);
        let broken = || -> Result<Response> {
            Ok(Response {
                code: 200,
                ..Default::default()
            })
        };
        let c = check_at(&path, 100, Ask::IfStale, &broken, &fetch);
        assert_eq!((api.calls(), c.latest.unwrap().version.as_str()), (1, "1.0.0"));
        for t in [100 + CHECK_EVERY, 100 + API_EVERY - CHECK_EVERY] {
            let c = check_at(&path, t, Ask::IfStale, &|| anyhow::bail!("dns"), &fetch);
            assert_eq!((api.calls(), c.checked_at, c.error), (1, t, None));
        }
        let c = check_at(&path, 100 + API_EVERY, Ask::IfStale, &broken, &fetch);
        assert_eq!(c.error.as_deref(), Some("offline"));
        // The API's error stands while it isn't asked again.
        let c = check_at(
            &path,
            100 + API_EVERY + CHECK_EVERY,
            Ask::IfStale,
            &broken,
            &fetch,
        );
        assert_eq!((api.calls(), c.error.as_deref()), (2, Some("offline")));
        // The background check skips the staleness test, not the API's limit.
        check_at(
            &path,
            100 + API_EVERY + CHECK_EVERY + 1,
            Ask::Due,
            &broken,
            &fetch,
        );
        assert_eq!(api.calls(), 2);
        let c = check_at(&path, 100 + 2 * API_EVERY, Ask::IfStale, &broken, &fetch);
        assert_eq!((api.calls(), c.error), (3, None));
        assert_eq!(api.sent.borrow()[2].as_deref(), Some("\"e1\""));
    }

    #[test]
    fn a_forced_check_asks_at_once() {
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("upgrade-check.json");
        let api = Api::new(vec![Ok(ok("v1.0.0", "\"e1\"")), Ok(not_modified())]);
        let fetch = |e: Option<&str>| api.fetch(e);
        let heads = RefCell::new(0);
        let head = || {
            *heads.borrow_mut() += 1;
            redirect("v1.0.0")
        };
        check_at(&path, 50, Ask::IfStale, &head, &fetch);
        // Fresh, but forced: the HEAD says nothing changed.
        let c = check_at(&path, 51, Ask::Now, &head, &fetch);
        assert_eq!((*heads.borrow(), api.calls(), c.checked_at), (2, 1, 51));
        // Without the redirect, forced lifts the API's hourly limit.
        let c = check_at(&path, 52, Ask::Now, &|| anyhow::bail!("dns"), &fetch);
        assert_eq!(api.calls(), 2);
        assert_eq!(c.latest.unwrap().version, "1.0.0");
    }

    #[test]
    fn an_old_cache_file_still_loads() {
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("upgrade-check.json");
        std::fs::write(
            &path,
            r#"{"checked_at":7,"etag":"\"e\"","latest":{"version":"0.1.0","url":"u","notes":"n","published_at":null},"error":null,"upgrade_error":null,"hinted":null}"#,
        )
        .unwrap();
        let c = load_cache(&path);
        assert_eq!((c.checked_at, c.api_at), (7, 0));
        assert_eq!(c.latest.unwrap().version, "0.1.0");
    }

    #[test]
    fn a_failed_check_is_recorded_and_keeps_the_last_release() {
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("upgrade-check.json");
        let no_head = || anyhow::bail!("dns");
        check_at(&path, 10, Ask::Now, &no_head, &|_| Ok(ok("v1.0.0", "x")));
        let c = check_at(&path, 10, Ask::Now, &no_head, &|_| anyhow::bail!("offline"));
        assert_eq!(c.error.as_deref(), Some("offline"));
        assert_eq!(c.latest.unwrap().version, "1.0.0");
        let c = check_at(&path, 11, Ask::Now, &no_head, &|_| {
            Ok(Response {
                code: 403,
                ..Default::default()
            })
        });
        assert_eq!(c.error.as_deref(), Some("GitHub answered 403"));
        // The next success clears it.
        let c = check_at(&path, 12, Ask::Now, &no_head, &|_| Ok(ok("v1.0.1", "y")));
        assert_eq!(c.error, None);
    }

    #[test]
    fn no_etag_is_sent_without_a_release_to_fall_back_on() {
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("upgrade-check.json");
        save_cache(
            &path,
            &Cache {
                etag: Some("\"stale\"".into()),
                ..Default::default()
            },
        )
        .unwrap();
        let seen = RefCell::new(Some(String::new()));
        check_at(&path, 5, Ask::IfStale, &|| redirect("v1.0.0"), &|e| {
            *seen.borrow_mut() = e.map(str::to_string);
            Ok(ok("v1.0.0", "z"))
        });
        assert_eq!(*seen.borrow(), None);
    }

    #[test]
    fn a_clock_going_back_makes_the_cache_stale() {
        let c = Cache {
            checked_at: 5000,
            ..Default::default()
        };
        assert!(!is_stale(&c, 5000 + 10));
        assert!(is_stale(&c, 100));
        assert!(is_stale(&c, 5000 + CHECK_EVERY));
    }

    #[test]
    fn parses_curl_output_after_redirects() {
        let raw = "HTTP/1.1 301 Moved Permanently\r\nLocation: x\r\n\r\n\
                   HTTP/2 200\r\ncontent-type: application/json\r\nETag: W/\"abc\"\r\n\r\n{\"a\":1}";
        let r = parse_response(raw).unwrap();
        assert_eq!(r.code, 200);
        assert_eq!(r.etag.as_deref(), Some("W/\"abc\""));
        assert_eq!(r.location, None, "the last response's headers only");
        assert_eq!(r.body, "{\"a\":1}");
        let r = parse_response("HTTP/2 304\r\netag: \"q\"\r\n\r\n").unwrap();
        assert_eq!((r.code, r.body.as_str()), (304, ""));
        assert!(parse_response("garbage").is_err());
    }

    #[test]
    fn rejects_releases_without_a_version_tag() {
        assert!(parse_release(&release_json("nightly")).is_err());
        assert_eq!(parse_release(&release_json("v0.4.1")).unwrap().version, "0.4.1");
    }

    #[test]
    fn a_binary_in_the_cellar_came_from_the_formula() {
        let t = tempfile::tempdir().unwrap();
        let prefix = t.path();
        let cellar = prefix.join("Cellar/clove/0.1.14/bin");
        std::fs::create_dir_all(&cellar).unwrap();
        std::fs::write(cellar.join("clove"), "").unwrap();
        std::fs::create_dir_all(prefix.join("bin")).unwrap();
        std::os::unix::fs::symlink(cellar.join("clove"), prefix.join("bin/clove")).unwrap();
        assert!(from_formula(&prefix.join("bin/clove"), prefix));
        assert!(from_formula(&cellar.join("clove"), prefix));
        // A cargo build, or another formula's Cellar, is not ours.
        let other = prefix.join("Cellar/clove-nightly/bin");
        std::fs::create_dir_all(&other).unwrap();
        std::fs::write(other.join("clove"), "").unwrap();
        assert!(!from_formula(&other.join("clove"), prefix));
        let cargo = prefix.join(".cargo/bin");
        std::fs::create_dir_all(&cargo).unwrap();
        std::fs::write(cargo.join("clove"), "").unwrap();
        assert!(!from_formula(&cargo.join("clove"), prefix));
    }

    #[test]
    fn reads_linux_appimage_path_from_cask_config_or_default() {
        let t = tempfile::tempdir().unwrap();
        let prefix = t.path().join("brew");
        let home = t.path().join("home");
        let meta = prefix.join("Caskroom").join(CASK).join(".metadata");
        std::fs::create_dir_all(&meta).unwrap();

        assert_eq!(
            linux_appimage_path_in(&prefix, &home),
            home.join("Applications").join(LINUX_APPIMAGE_NAME)
        );

        let cfg = meta.join("config.json");
        std::fs::write(&cfg, "not json").unwrap();
        assert_eq!(
            linux_appimage_path_in(&prefix, &home),
            home.join("Applications").join(LINUX_APPIMAGE_NAME)
        );

        std::fs::write(&cfg, r#"{"default":{"appimagedir":"~/Apps"}}"#).unwrap();
        assert_eq!(
            linux_appimage_path_in(&prefix, &home),
            home.join("Apps").join(LINUX_APPIMAGE_NAME)
        );

        std::fs::write(
            &cfg,
            r#"{"env":{"appimagedir":"~/EnvApps"},"default":{"appimagedir":"~/Apps"}}"#,
        )
        .unwrap();
        assert_eq!(
            linux_appimage_path_in(&prefix, &home),
            home.join("EnvApps").join(LINUX_APPIMAGE_NAME)
        );

        let cfg_json = concat!(
            r#"{"explicit":{"appimagedir":"~"},"#,
            r#""env":{"appimagedir":"~/EnvApps"},"#,
            r#""default":{"appimagedir":"~/Apps"}}"#,
        );
        std::fs::write(&cfg, cfg_json).unwrap();
        assert_eq!(
            linux_appimage_path_in(&prefix, &home),
            home.join(LINUX_APPIMAGE_NAME)
        );

        std::fs::write(&cfg, r#"{"explicit":{"appimagedir":"/opt/clove"}}"#).unwrap();
        assert_eq!(
            linux_appimage_path_in(&prefix, &home),
            PathBuf::from("/opt/clove").join(LINUX_APPIMAGE_NAME)
        );
    }

    #[test]
    fn reads_installed_cask_version_from_caskroom() {
        let t = tempfile::tempdir().unwrap();
        let prefix = t.path();
        assert_eq!(installed_cask_version_in(prefix), None);

        let caskroom = prefix.join("Caskroom").join(CASK);
        std::fs::create_dir_all(caskroom.join(".metadata")).unwrap();
        std::fs::create_dir_all(caskroom.join("not-a-version")).unwrap();
        std::fs::write(caskroom.join("9.9.9"), "").unwrap();
        assert_eq!(installed_cask_version_in(prefix), None);

        std::fs::create_dir_all(caskroom.join("0.1.30")).unwrap();
        std::fs::create_dir_all(caskroom.join("0.1.31")).unwrap();
        std::fs::create_dir_all(caskroom.join("0.2.0-rc.1")).unwrap();
        assert_eq!(installed_cask_version_in(prefix).as_deref(), Some("0.2.0-rc.1"));

        std::fs::create_dir_all(caskroom.join("0.2.0")).unwrap();
        assert_eq!(installed_cask_version_in(prefix).as_deref(), Some("0.2.0"));
    }

    #[test]
    fn linux_app_from_cask_checks_appimage_env_and_caskroom() {
        let t = tempfile::tempdir().unwrap();
        let prefix = t.path().join("brew");
        let home = t.path().join("home");
        let expected = home.join("Applications").join(LINUX_APPIMAGE_NAME);

        assert!(!app_from_cask_in(&prefix, &home, Some(&expected), true));
        assert!(!app_from_cask_in(&prefix, &home, Some(&expected), false));

        std::fs::create_dir_all(prefix.join("Caskroom").join(CASK)).unwrap();
        assert!(app_from_cask_in(&prefix, &home, None, true));
        assert!(!app_from_cask_in(&prefix, &home, None, false));

        let other = t.path().join("Downloads").join(LINUX_APPIMAGE_NAME);
        assert!(!app_from_cask_in(&prefix, &home, Some(&other), false));
        assert!(app_from_cask_in(&prefix, &home, Some(&expected), false));

        std::fs::create_dir_all(expected.parent().unwrap()).unwrap();
        std::fs::write(&expected, "").unwrap();
        let link = t.path().join("clove-link.AppImage");
        std::os::unix::fs::symlink(&expected, &link).unwrap();
        assert!(app_from_cask_in(&prefix, &home, Some(&link), false));
    }

    #[test]
    fn detects_linux_desktop_app_cmdline() {
        let custom = Path::new("/opt/apps/custom.AppImage");
        assert!(!is_linux_app_cmdline(b"", Some(custom)));
        assert!(!is_linux_app_cmdline(b"\0\0", Some(custom)));
        assert!(!is_linux_app_cmdline(b"clove\0upgrade\0", Some(custom)));
        assert!(!is_linux_app_cmdline(
            b"/home/linuxbrew/.linuxbrew/bin/clove\0--version\0",
            Some(custom)
        ));
        assert!(!is_linux_app_cmdline(b"clove\0clove-desktop\0", Some(custom)));

        assert!(is_linux_app_cmdline(b"clove-desktop\0", None));
        assert!(is_linux_app_cmdline(
            b"/tmp/.mount_clove123/usr/bin/clove-desktop\0--minimized\0",
            None
        ));
        assert!(is_linux_app_cmdline(b"clove.AppImage\0", None));
        assert!(is_linux_app_cmdline(
            b"/home/user/Applications/clove.AppImage\0",
            None
        ));
        assert!(!is_linux_app_cmdline(
            b"vim\0/home/user/Applications/clove.AppImage\0",
            None
        ));
        assert!(!is_linux_app_cmdline(b"chmod\0+x\0clove.AppImage\0", None));
        assert!(is_linux_app_cmdline(b"/opt/apps/custom.AppImage\0", Some(custom)));
        assert!(!is_linux_app_cmdline(b"/opt/apps/other.AppImage\0", Some(custom)));
    }
}
