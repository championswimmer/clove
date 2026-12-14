//! Detects how to warm a repo from the files it contains.

use crate::config::{Exec, Step};
use crate::toolchains::Toolchain;
use crate::util::which;
use std::path::Path;

fn s(v: &[&str]) -> Vec<String> {
    v.iter().map(|x| x.to_string()).collect()
}

/// What detection found: the steps, in run order, and the nested projects
/// it left out and why.
#[derive(Debug, Clone, Default)]
pub struct Detection {
    pub steps: Vec<Step>,
    pub plan: NestedPlan,
}

/// Steps in run order: environment managers first, then package managers
/// (which run inside the environment the first ones set up), then builds.
/// `max_installs` caps nested projects whose dependencies are installed (see
/// [`plan`]). Reused while the root listing and the index are unchanged.
pub fn detect(root: &Path, max_installs: usize) -> Detection {
    use crate::memo::Dep;
    let deps = [
        Dep::file(root),
        Dep::file(root.join(".git/index")),
        Dep::file(root.join("package.json")),
    ];
    crate::memo::get(
        &format!("detect:{}:{max_installs}", root.display()),
        &deps,
        || find_steps(root, max_installs),
    )
}

pub fn steps(root: &Path, max_installs: usize) -> Vec<Step> {
    detect(root, max_installs).steps
}

/// All or nothing per Install group and for builds: above a limit, which
/// ones to warm is the repo's call, not detection's.
pub fn plan(root: &Path, max_installs: usize) -> NestedPlan {
    detect(root, max_installs).plan
}

/// Which nested projects detection warms, and which it leaves to the config.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize)]
pub struct NestedPlan {
    /// Dirs whose dependencies are installed (`Kind::Install` toolchains).
    pub installs: Vec<String>,
    /// In groups (js, python, go, ...) with more nested projects than
    /// `nested_installs`: none of a group's are, and these are named instead.
    pub skipped_installs: Vec<String>,
    /// Those groups, with how many nested projects each has.
    pub skipped_groups: Vec<(String, usize)>,
    /// Dirs built in the golden image (`Kind::Build` toolchains).
    pub builds: Vec<String>,
    /// Over [`MAX_NESTED_BUILDS`].
    pub skipped_builds: Vec<String>,
    /// pnpm projects whose lockfile the pnpm that would install them can't
    /// read (see [`pnpm_unreadable`]): the install could only fail.
    pub unreadable_locks: Vec<String>,
    /// Dirs with a lockfile of their own that a parent workspace lists as a
    /// member: its install covers them, so they get no step.
    pub members: Vec<Member>,
    /// What was left out and why, for init, config, status and doctor.
    pub notes: Vec<NestedNote>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize)]
pub struct NestedNote {
    /// Projects that get nothing warmed; off for ones another step covers.
    pub warn: bool,
    pub what: String,
    pub dirs: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize)]
pub struct Member {
    pub dir: String,
    /// The workspace's dir, "" for the repo root.
    pub workspace: String,
}

impl NestedPlan {
    pub fn skipped(&self) -> Vec<String> {
        let mut v: Vec<String> = self
            .skipped_installs
            .iter()
            .chain(&self.skipped_builds)
            .chain(&self.unreadable_locks)
            .cloned()
            .collect();
        v.sort();
        v.dedup();
        v
    }
}

/// An Install group, its nested project dirs, and whether they get installed.
type InstallGroup = (&'static str, Vec<String>, bool);

/// Workspace membership is per ecosystem: an Install group, or a Build
/// toolchain's id (cargo).
fn family(t: &Toolchain) -> &'static str {
    match t.kind {
        crate::toolchains::Kind::Build => t.id,
        _ => t.group,
    }
}

fn find_steps(root: &Path, max_installs: usize) -> Detection {
    use crate::toolchains::{Kind, TOOLCHAINS};
    let applies = |t: &Toolchain, dir: &str| t.applies(root, dir);
    let in_family = |fam: &str, dir: &str| {
        TOOLCHAINS
            .iter()
            .any(|t| t.kind != Kind::Env && family(t) == fam && applies(t, dir))
    };
    let dirs = nested_projects(root);
    let mut ws = Workspaces::new(root);
    let mut members: Vec<Member> = vec![];
    // Nested projects of a family, minus the members of a parent workspace.
    let mut own = |fam: &str| -> Vec<String> {
        let mut v = vec![];
        for d in dirs.iter().filter(|d| in_family(fam, d)) {
            match ws.member_of(d, fam, |a| in_family(fam, a)) {
                Some(w) => {
                    if !members.iter().any(|m| m.dir == *d) {
                        members.push(Member {
                            dir: d.clone(),
                            workspace: w,
                        });
                    }
                }
                None => v.push(d.clone()),
            }
        }
        v
    };

    // Install groups in registry order, except JavaScript last: a JS project
    // may point into what another package manager puts in the tree (Phoenix
    // assets import `deps/phoenix` from `mix deps.get`, Laravel ones `vendor/`
    // from composer), and nothing goes the other way.
    let mut groups: Vec<InstallGroup> = vec![];
    for t in TOOLCHAINS.iter().filter(|t| t.kind == Kind::Install) {
        if !groups.iter().any(|(g, _, _)| *g == t.group) {
            groups.push((t.group, vec![], true));
        }
    }
    groups.sort_by_key(|(g, _, _)| *g == "js");
    let mut unreadable: Vec<(String, String)> = vec![];
    for (g, found, ok) in &mut groups {
        *found = own(g);
        if *g == "js" {
            found.retain(|d| match pnpm_unreadable(root, d) {
                Some(why) => {
                    unreadable.push((d.clone(), why));
                    false
                }
                None => true,
            });
        }
        *ok = found.len() <= max_installs;
    }
    let mut builds: Vec<String> = vec![];
    for t in TOOLCHAINS.iter().filter(|t| t.kind == Kind::Build) {
        for d in own(family(t)) {
            if !builds.contains(&d) {
                builds.push(d);
            }
        }
    }
    builds.sort();
    members.sort_by(|a, b| a.dir.cmp(&b.dir));
    let (builds, skipped_builds) = if builds.len() <= MAX_NESTED_BUILDS {
        (builds, vec![])
    } else {
        (vec![], builds)
    };
    // In `dirs` order, each once.
    let union = |within: bool| -> Vec<String> {
        dirs.iter()
            .filter(|d| groups.iter().any(|(_, g, ok)| *ok == within && g.contains(d)))
            .cloned()
            .collect()
    };
    let mut notes: Vec<NestedNote> = groups
        .iter()
        .filter(|(_, _, ok)| !ok)
        .map(|(g, d, _)| NestedNote {
            warn: true,
            what: format!(
                "{g}: {} nested projects, more than nested_installs ({max_installs}), so none get installed",
                d.len()
            ),
            dirs: d.clone(),
        })
        .collect();
    if !skipped_builds.is_empty() {
        notes.push(NestedNote {
            warn: true,
            what: format!(
                "cargo: {} nested workspaces, more than {MAX_NESTED_BUILDS}, so none get built",
                skipped_builds.len()
            ),
            dirs: skipped_builds.clone(),
        });
    }
    if !unreadable.is_empty() {
        notes.push(NestedNote {
            warn: true,
            what: "pnpm can't read their lockfile, so they get no install".into(),
            dirs: unreadable.iter().map(|(d, why)| format!("{d} ({why})")).collect(),
        });
    }
    if !members.is_empty() {
        notes.push(NestedNote {
            warn: false,
            what: "members of a parent workspace, installed with it".into(),
            dirs: members
                .iter()
                .map(|m| match m.workspace.as_str() {
                    "" => format!("{} (root workspace)", m.dir),
                    w => format!("{} ({w})", m.dir),
                })
                .collect(),
        });
    }
    let plan = NestedPlan {
        notes,
        installs: union(true),
        skipped_installs: union(false),
        skipped_groups: groups
            .iter()
            .filter(|(_, _, ok)| !ok)
            .map(|(g, d, _)| (g.to_string(), d.len()))
            .collect(),
        builds: builds.clone(),
        skipped_builds,
        unreadable_locks: unreadable.into_iter().map(|(d, _)| d).collect(),
        members,
    };

    let mut out = vec![];
    // Environment managers, at the root only.
    for t in TOOLCHAINS.iter().filter(|t| t.kind == Kind::Env) {
        if applies(t, "") {
            out.extend(toolchain_steps(root, t, ""));
        }
    }
    // Package managers per project dir: the root, then its nested projects
    // (a Tauri app's `src-tauri`, a `site/`, a monorepo's packages outside
    // its workspace). Installs first, group by group, then builds, which may
    // need them.
    for (g, found, ok) in groups {
        let nested = if ok { found } else { vec![] };
        for d in std::iter::once(String::new()).chain(nested) {
            let first = TOOLCHAINS
                .iter()
                .find(|t| t.kind == Kind::Install && t.group == g && applies(t, &d));
            if let Some(t) = first {
                let mut steps = toolchain_steps(root, t, &d);
                if t.id == "pnpm" && !d.is_empty() && pnpm_workspace_above(root, &d) {
                    for s in &mut steps {
                        for c in [&mut s.warm, &mut s.setup].into_iter().flatten() {
                            *c = c.replace("pnpm install", "pnpm install --ignore-workspace");
                        }
                    }
                }
                out.extend(steps);
            }
        }
    }
    for t in TOOLCHAINS.iter().filter(|t| t.kind == Kind::Build) {
        for d in std::iter::once(String::new()).chain(builds.iter().cloned()) {
            if applies(t, &d) {
                out.extend(toolchain_steps(root, t, &d));
            }
        }
    }
    Detection { steps: out, plan }
}

/// Why the pnpm that installs `dir` can't read its `pnpm-lock.yaml`, if it
/// can't: pnpm 9 and later read lockfile v9 only, and fail a frozen install
/// on an older one (pnpm 8 wrote v6). The pnpm that runs is the one
/// `packageManager` names, the project's own first, then the repo root's;
/// with neither, nothing is skipped.
fn pnpm_unreadable(root: &Path, dir: &str) -> Option<String> {
    let lock = std::fs::read_to_string(root.join(dir).join("pnpm-lock.yaml")).ok()?;
    let pnpm = [dir, ""].iter().find_map(|d| pnpm_major(&root.join(d)))?;
    let lock = lock_major(&lock)?;
    (pnpm >= 9 && lock < 9).then(|| format!("lockfile v{lock}, pnpm {pnpm} reads v9"))
}

/// The major version in `package.json`'s `"packageManager": "pnpm@10.4.1"`.
fn pnpm_major(dir: &Path) -> Option<u32> {
    let pkg: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(dir.join("package.json")).ok()?).ok()?;
    let v = pkg["packageManager"].as_str()?.strip_prefix("pnpm@")?;
    v.split('.').next()?.parse().ok()
}

/// The major of `lockfileVersion: '9.0'` (or `"6.0"`, `5.4`).
fn lock_major(lock: &str) -> Option<u32> {
    let v = lock
        .lines()
        .find_map(|l| l.strip_prefix("lockfileVersion:"))?
        .trim()
        .trim_matches(|c| c == '\'' || c == '"');
    v.split('.').next()?.parse().ok()
}

/// A nested pnpm project below a `pnpm-workspace.yaml` that doesn't list it
/// (one that does is a member, with no step): a plain `pnpm install` there
/// would install that workspace instead. One with its own
/// `pnpm-workspace.yaml` is fine: pnpm stops at the nearest.
fn pnpm_workspace_above(root: &Path, dir: &str) -> bool {
    !root.join(dir).join("pnpm-workspace.yaml").exists()
        && dir
            .rmatch_indices('/')
            .map(|(i, _)| &dir[..i])
            .chain(std::iter::once(""))
            .any(|a| root.join(a).join("pnpm-workspace.yaml").exists())
}

/// `t`'s steps for `dir`, tagged with its id.
fn toolchain_steps(root: &Path, t: &Toolchain, dir: &str) -> Vec<Step> {
    (t.steps)(&root.join(dir))
        .iter()
        .map(|spec| {
            in_dir(
                dir,
                Step {
                    name: format!("{}{}", t.id, spec.suffix),
                    warm: spec.warm.map(Into::into),
                    setup: spec.setup.map(Into::into),
                    watch: s(spec.watch),
                    wrap: spec.wrap,
                    tool: Some(t.id.into()),
                    ..Default::default()
                },
            )
        })
        .collect()
}

/// A lockfile below a dir with one of these names belongs to a sample, a
/// copy, a scaffold or build output, not to a project to warm.
const NOT_PROJECTS: &[&str] = &[
    "node_modules",
    "bower_components",
    "vendor",
    "third_party",
    "third-party",
    "target",
    "dist",
    ".venv",
    "venv",
    "fixtures",
    "fixture",
    "__fixtures__",
    "testdata",
    "test-data",
    "test_data",
    "test",
    "tests",
    "__tests__",
    "__mocks__",
    "__snapshots__",
    "examples",
    "example",
    "samples",
    "templates",
    "template",
    "scaffold",
    "scaffolds",
    "boilerplate",
];

/// Nested projects whose dependencies are installed by default, per Install
/// group (the `nested_installs` setting). Installs are cheap to keep in the
/// golden image: clones share them, and rerun one only when its lockfile
/// changes.
pub const DEFAULT_NESTED_INSTALLS: usize = 25;

/// Nested Rust workspaces built in the golden image. Compiling is the costly
/// part, so a repo with more leaves them to the config.
pub const MAX_NESTED_BUILDS: usize = 3;

/// Dirs below `root`, at any depth, holding a lockfile git tracks and doesn't
/// ignore. Git's index is the walk: untracked files (built or vendored copies,
/// other worktrees) and submodules' contents never show up, and `.gitignore`
/// files at every level apply.
pub fn nested_projects(root: &Path) -> Vec<String> {
    use crate::toolchains::{Kind, files};
    let patterns: Vec<String> = [files(Kind::Install), files(Kind::Build)]
        .concat()
        .iter()
        .map(|f| format!("**/{f}"))
        .collect();
    let ls = |flags: &[&str]| -> Vec<String> {
        let o = crate::git::cmd(root)
            .arg("ls-files")
            .args(flags)
            .args(["-z", "--"])
            .args(&patterns)
            .output();
        match o {
            Ok(o) if o.status.success() => o
                .stdout
                .split(|b| *b == 0)
                .filter(|f| !f.is_empty())
                .map(|f| String::from_utf8_lossy(f).into_owned())
                .collect(),
            _ => vec![],
        }
    };
    // Tracked, but matching an ignore rule: added with `git add -f`.
    let ignored: std::collections::HashSet<String> = ls(&["--cached", "--ignored", "--exclude-standard"])
        .into_iter()
        .collect();
    let mut dirs = std::collections::BTreeSet::new();
    for f in ls(&[]) {
        if ignored.contains(&f) {
            continue;
        }
        let Some((dir, _)) = f.rsplit_once('/') else {
            continue;
        };
        if !dir.split('/').any(|p| NOT_PROJECTS.contains(&p)) {
            dirs.insert(dir.to_string());
        }
    }
    dirs.into_iter().collect()
}

/// The workspaces nested projects may belong to, read once per dir and family.
struct Workspaces<'a> {
    root: &'a Path,
    seen: std::collections::HashMap<(String, String), Option<Globs>>,
}

impl<'a> Workspaces<'a> {
    fn new(root: &'a Path) -> Self {
        Self {
            root,
            seen: Default::default(),
        }
    }

    /// The nearest dir above `dir` that is a project of `fam` (`is_project`)
    /// and lists `dir` as a member of its workspace.
    fn member_of(&mut self, dir: &str, fam: &str, is_project: impl Fn(&str) -> bool) -> Option<String> {
        let above = dir
            .rmatch_indices('/')
            .map(|(i, _)| &dir[..i])
            .chain(std::iter::once(""));
        for a in above {
            let rel = if a.is_empty() { dir } else { &dir[a.len() + 1..] };
            let key = (a.to_string(), fam.to_string());
            if !self.seen.contains_key(&key) {
                let g = declared(&self.root.join(a), fam);
                self.seen.insert(key.clone(), g);
            }
            if self.seen[&key].as_ref().is_some_and(|g| g.matches(rel)) && is_project(a) {
                return Some(a.to_string());
            }
        }
        None
    }
}

/// A workspace's member patterns, relative to its dir.
#[derive(Debug, Clone, Default)]
struct Globs {
    include: Vec<String>,
    exclude: Vec<String>,
}

impl Globs {
    fn add(&mut self, p: &str) {
        let (list, p) = match p.trim().strip_prefix('!') {
            Some(p) => (&mut self.exclude, p),
            None => (&mut self.include, p.trim()),
        };
        let p = p.trim_start_matches("./").trim_end_matches('/');
        if !p.is_empty() {
            list.push(p.to_string());
        }
    }

    fn matches(&self, rel: &str) -> bool {
        self.include.iter().any(|p| glob_match(p, rel)) && !self.exclude.iter().any(|p| glob_match(p, rel))
    }
}

/// The members a workspace in `dir` declares for `fam`: pnpm's
/// `pnpm-workspace.yaml` or `workspaces` in `package.json` (npm, yarn, bun),
/// uv's `[tool.uv.workspace]`, `go.work`, and cargo's `[workspace]`.
fn declared(dir: &Path, fam: &str) -> Option<Globs> {
    let read = |f: &str| std::fs::read_to_string(dir.join(f)).ok();
    let toml_list = |v: Option<&toml::Value>, key: &str| -> Vec<String> {
        v.and_then(|t| t.get(key))
            .and_then(|l| l.as_array())
            .into_iter()
            .flatten()
            .filter_map(|x| x.as_str().map(str::to_string))
            .collect()
    };
    let mut g = Globs::default();
    match fam {
        "js" => {
            for p in read("pnpm-workspace.yaml")
                .map(|y| yaml_list(&y, "packages"))
                .unwrap_or_default()
            {
                g.add(&p);
            }
            let pkg = read("package.json").and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok());
            if let Some(w) = pkg.as_ref().map(|j| &j["workspaces"]) {
                for p in w
                    .as_array()
                    .or_else(|| w["packages"].as_array())
                    .into_iter()
                    .flatten()
                {
                    if let Some(p) = p.as_str() {
                        g.add(p);
                    }
                }
            }
        }
        "python" => {
            let t = read("pyproject.toml").and_then(|s| toml::from_str::<toml::Table>(&s).ok())?;
            let ws = t
                .get("tool")
                .and_then(|t| t.get("uv"))
                .and_then(|t| t.get("workspace"));
            g.include = toml_list(ws, "members");
            g.exclude = toml_list(ws, "exclude");
        }
        "go" => {
            for p in go_work_uses(&read("go.work")?) {
                g.add(&p);
            }
        }
        "cargo" => {
            let t = read("Cargo.toml").and_then(|s| toml::from_str::<toml::Table>(&s).ok())?;
            g.include = toml_list(t.get("workspace"), "members");
            g.exclude = toml_list(t.get("workspace"), "exclude");
        }
        _ => {}
    }
    (!g.include.is_empty()).then_some(g)
}

/// The string items of a top-level YAML list, enough for
/// `pnpm-workspace.yaml`'s `packages`: block (`- "a"`) or flow (`[a, b]`).
fn yaml_list(yaml: &str, key: &str) -> Vec<String> {
    let unquote = |s: &str| {
        let s = s.split(" #").next().unwrap_or("").trim();
        s.trim_matches(|c| c == '"' || c == '\'').to_string()
    };
    let mut out = vec![];
    let mut inside = false;
    for line in yaml.lines() {
        let t = line.trim();
        if t.is_empty() || t.starts_with('#') {
            continue;
        }
        if !line.starts_with([' ', '\t', '-']) {
            inside = false;
            if let Some(rest) = line
                .strip_prefix(key)
                .and_then(|r| r.trim_start().strip_prefix(':'))
            {
                let rest = rest.trim();
                match rest.strip_prefix('[').and_then(|r| r.split(']').next()) {
                    Some(flow) => out.extend(flow.split(',').map(unquote).filter(|s| !s.is_empty())),
                    None => inside = rest.is_empty(),
                }
            }
            continue;
        }
        if inside && let Some(item) = t.strip_prefix('-') {
            out.push(unquote(item));
        }
    }
    out
}

/// The dirs a `go.work` uses: `use ./a` and `use ( ./a ./b )`.
fn go_work_uses(work: &str) -> Vec<String> {
    let mut out = vec![];
    let mut block = false;
    for line in work.lines() {
        let t = line.split("//").next().unwrap_or("").trim();
        if block {
            if t.starts_with(')') {
                block = false;
            } else if !t.is_empty() {
                out.push(t.trim_matches('"').to_string());
            }
        } else if let Some(rest) = t.strip_prefix("use") {
            let rest = rest.trim();
            if rest.starts_with('(') {
                block = true;
            } else if !rest.is_empty() {
                out.push(rest.trim_matches('"').to_string());
            }
        }
    }
    out
}

/// Workspace globs: `*` and `?` within a path segment, `**` across any.
fn glob_match(pat: &str, path: &str) -> bool {
    fn segs(p: &[&str], s: &[&str]) -> bool {
        match p.split_first() {
            None => s.is_empty(),
            Some((&"**", rest)) => (0..=s.len()).any(|i| segs(rest, &s[i..])),
            Some((first, rest)) => {
                !s.is_empty() && seg(first.as_bytes(), s[0].as_bytes()) && segs(rest, &s[1..])
            }
        }
    }
    fn seg(p: &[u8], s: &[u8]) -> bool {
        match p.split_first() {
            None => s.is_empty(),
            Some((b'*', rest)) => (0..=s.len()).any(|i| seg(rest, &s[i..])),
            Some((b'?', rest)) => !s.is_empty() && seg(rest, &s[1..]),
            Some((c, rest)) => s.first() == Some(c) && seg(rest, &s[1..]),
        }
    }
    let p: Vec<&str> = pat.split('/').filter(|x| !x.is_empty() && *x != ".").collect();
    let s: Vec<&str> = path.split('/').collect();
    segs(&p, &s)
}

/// Runs `step` in `dir`: its name gets the dir (`pnpm-apps-desktop`, safe in
/// log file names), its commands `cd` there, its watch paths are prefixed.
fn in_dir(dir: &str, mut step: Step) -> Step {
    if dir.is_empty() {
        return step;
    }
    step.name = format!("{}-{}", step.name, dir.replace('/', "-"));
    let cd = format!("cd {} && ", shell_quote(dir));
    step.warm = step.warm.map(|c| format!("{cd}{c}"));
    step.setup = step.setup.map(|c| format!("{cd}{c}"));
    step.watch = step.watch.iter().map(|w| format!("{dir}/{w}")).collect();
    step
}

fn shell_quote(s: &str) -> String {
    if s.chars().all(|c| c.is_ascii_alphanumeric() || "/._-".contains(c)) {
        s.to_string()
    } else {
        format!("'{}'", s.replace('\'', r"'\''"))
    }
}

pub fn resolve_exec(exec: Exec, root: &Path) -> Exec {
    if exec != Exec::Auto {
        return exec;
    }
    if root.join(".envrc").exists() && which("direnv").is_some() {
        Exec::Direnv
    } else if (root.join("mise.toml").exists() || root.join(".mise.toml").exists()) && which("mise").is_some()
    {
        Exec::Mise
    } else {
        Exec::None
    }
}

/// Wraps a shell command so it runs inside the repo's environment.
pub fn wrap(exec: Exec, command: &str) -> Vec<String> {
    match exec {
        Exec::Direnv => s(&["direnv", "exec", ".", "sh", "-c", command]),
        Exec::Mise => s(&["mise", "exec", "--", "sh", "-c", command]),
        Exec::None | Exec::Auto => s(&["sh", "-c", command]),
    }
}

/// The binary a step's `tool` needs on PATH, for `clove doctor`.
pub fn required_tool(step: &Step) -> Option<&'static str> {
    crate::toolchains::of(step).map(|t| t.bin)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_in_order() {
        let d = tempfile::tempdir().unwrap();
        for f in ["mise.toml", ".envrc", "pnpm-lock.yaml"] {
            std::fs::write(d.path().join(f), "").unwrap();
        }
        let names: Vec<_> = steps(d.path(), DEFAULT_NESTED_INSTALLS)
            .into_iter()
            .map(|s| s.name)
            .collect();
        assert_eq!(names, ["mise-trust", "mise", "direnv-allow", "direnv", "pnpm"]);
    }

    #[test]
    fn detects_rust_and_nested_projects() {
        let d = tempfile::tempdir().unwrap();
        let r = d.path();
        let files = [
            "Cargo.lock",
            "pnpm-lock.yaml",
            "apps/desktop/pnpm-lock.yaml",
            "apps/desktop/src-tauri/Cargo.lock",
            "site/package-lock.json",
            "tests/fixtures/x/Cargo.lock",
            "a/b/c/d/Cargo.lock",
        ];
        for f in files {
            std::fs::create_dir_all(r.join(f).parent().unwrap()).unwrap();
            std::fs::write(r.join(f), "").unwrap();
        }
        // Untracked lockfiles don't count.
        std::fs::create_dir_all(r.join("scratch")).unwrap();
        std::fs::write(r.join("scratch/yarn.lock"), "").unwrap();
        let git = |a: &[&str]| {
            assert!(
                std::process::Command::new(crate::git::bin())
                    .arg("-C")
                    .arg(r)
                    .args(a)
                    .output()
                    .unwrap()
                    .status
                    .success()
            )
        };
        git(&["init", "-q"]);
        git(&[
            "add",
            "--",
            "Cargo.lock",
            "pnpm-lock.yaml",
            "apps",
            "site",
            "tests",
            "a",
        ]);

        let steps = steps(r, DEFAULT_NESTED_INSTALLS);
        let names: Vec<_> = steps.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "pnpm",
                "pnpm-apps-desktop",
                "npm-site",
                "cargo",
                "cargo-a-b-c-d",
                "cargo-apps-desktop-src-tauri"
            ]
        );
        let desk = &steps[1];
        assert_eq!(
            desk.warm.as_deref(),
            Some("cd apps/desktop && pnpm install --frozen-lockfile")
        );
        assert!(desk.watch.contains(&"apps/desktop/pnpm-lock.yaml".to_string()));
        assert_eq!(required_tool(desk), Some("pnpm"));
        assert_eq!(required_tool(&steps[4]), Some("cargo"));
        assert!(steps[3].setup.is_none(), "cargo builds incrementally in clones");
    }

    fn git_repo(files: &[&str]) -> tempfile::TempDir {
        let d = tempfile::tempdir().unwrap();
        let r = d.path();
        for f in files {
            let p = r.join(f);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, "").unwrap();
        }
        let run = |args: &[&str]| {
            std::process::Command::new(crate::git::bin())
                .arg("-C")
                .arg(r)
                .args(args)
                .status()
                .unwrap()
                .success()
        };
        assert!(run(&["init", "-q"]) && run(&["add", "."]));
        d
    }

    #[test]
    fn nested_installs_up_to_the_limit_and_none_above() {
        let mut files = vec!["pnpm-lock.yaml".to_string()];
        for i in 0..4 {
            files.push(format!("packages/p{i}/pnpm-lock.yaml"));
        }
        let refs: Vec<&str> = files.iter().map(String::as_str).collect();
        let d = git_repo(&refs);
        let names = |max| {
            steps(d.path(), max)
                .into_iter()
                .map(|s| s.name)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            names(10),
            [
                "pnpm",
                "pnpm-packages-p0",
                "pnpm-packages-p1",
                "pnpm-packages-p2",
                "pnpm-packages-p3"
            ]
        );
        // Above the limit: none of them, named instead.
        assert_eq!(names(3), ["pnpm"]);
        assert_eq!(plan(d.path(), 3).skipped_installs.len(), 4);
        assert_eq!(names(0), ["pnpm"], "0 turns nested installs off");
    }

    #[test]
    fn rust_builds_have_their_own_lower_limit() {
        let mut files = vec!["pnpm-lock.yaml".to_string(), "web/pnpm-lock.yaml".to_string()];
        for i in 0..=MAX_NESTED_BUILDS {
            files.push(format!("crates/c{i}/Cargo.lock"));
        }
        let refs: Vec<&str> = files.iter().map(String::as_str).collect();
        let d = git_repo(&refs);
        let names: Vec<_> = steps(d.path(), 10).into_iter().map(|s| s.name).collect();
        assert_eq!(
            names,
            ["pnpm", "pnpm-web"],
            "too many crates: none built, installs still warmed"
        );
        let p = plan(d.path(), 10);
        assert_eq!(p.skipped_builds.len(), MAX_NESTED_BUILDS + 1);
        assert!(p.skipped_installs.is_empty());
    }

    #[test]
    fn without_git_only_the_root_counts() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(d.path().join("sub")).unwrap();
        std::fs::write(d.path().join("sub/Cargo.lock"), "").unwrap();
        std::fs::write(d.path().join("Cargo.lock"), "").unwrap();
        let names: Vec<_> = steps(d.path(), DEFAULT_NESTED_INSTALLS)
            .into_iter()
            .map(|s| s.name)
            .collect();
        assert_eq!(names, ["cargo"]);
    }

    /// A git repo with `files` (path, contents), all tracked.
    fn tracked(files: &[(&str, &str)]) -> tempfile::TempDir {
        let d = tempfile::tempdir().unwrap();
        for (f, body) in files {
            let p = d.path().join(f);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, body).unwrap();
        }
        crate::git::run_ok(d.path(), &["init", "-q"]).unwrap();
        crate::git::run_ok(d.path(), &["add", "-A"]).unwrap();
        d
    }

    fn names_of(root: &Path) -> Vec<String> {
        steps(root, DEFAULT_NESTED_INSTALLS)
            .into_iter()
            .map(|s| s.name)
            .collect()
    }

    #[test]
    fn finds_projects_at_any_depth() {
        // Railway's monorepo: three frontends five to seven levels down.
        let d = tracked(&[
            ("pnpm-lock.yaml", ""),
            (
                "pnpm-workspace.yaml",
                "packages:\n  - \"packages/*\"\n  - \"!packages/bots\"\n",
            ),
            (
                "packages/_common/go/balise/internal/handlers/console/frontend/pnpm-lock.yaml",
                "",
            ),
            ("packages/scylladb/manager-ui/web/pnpm-lock.yaml", ""),
            ("packages/raildev/clients/web-ui/bun.lock", ""),
            ("packages/bots/pnpm-lock.yaml", ""),
            ("packages/bots/pnpm-workspace.yaml", "packages:\n  - apps/*\n"),
        ]);
        assert_eq!(
            plan(d.path(), DEFAULT_NESTED_INSTALLS).installs,
            [
                "packages/_common/go/balise/internal/handlers/console/frontend",
                "packages/bots",
                "packages/raildev/clients/web-ui",
                "packages/scylladb/manager-ui/web",
            ]
        );
        assert!(names_of(d.path()).contains(&"bun-packages-raildev-clients-web-ui".to_string()));
        // Below the root's pnpm workspace, outside its globs: pnpm needs
        // telling, unless the project has a workspace file of its own.
        let s = steps(d.path(), DEFAULT_NESTED_INSTALLS);
        let web = s
            .iter()
            .find(|s| s.name == "pnpm-packages-scylladb-manager-ui-web")
            .unwrap();
        assert_eq!(
            web.warm.as_deref(),
            Some("cd packages/scylladb/manager-ui/web && pnpm install --ignore-workspace --frozen-lockfile")
        );
        for plain in ["pnpm", "pnpm-packages-bots"] {
            let w = s
                .iter()
                .find(|s| s.name == plain)
                .unwrap()
                .warm
                .as_deref()
                .unwrap();
            assert!(!w.contains("--ignore-workspace"), "{w}");
        }
    }

    #[test]
    fn skips_ignored_and_sample_dirs() {
        let d = tracked(&[
            ("pnpm-lock.yaml", ""),
            (".gitignore", "generated/\n"),
            ("app/node_modules/dep/package-lock.json", ""),
            ("web/dist/yarn.lock", ""),
            ("go/vulncheck/testdata/monorepo/pnpm-lock.yaml", ""),
            ("e2e/fixtures/node-pnpm/pnpm-lock.yaml", ""),
            ("ui/src/__fixtures__/x/yarn.lock", ""),
            ("create-app/templates/react/package-lock.json", ""),
            ("docs/examples/demo/bun.lock", ""),
            ("svc/.venv/lib/uv.lock", ""),
            ("site/package-lock.json", ""),
        ]);
        // Tracked although ignored (`git add -f`), and untracked: neither counts.
        std::fs::create_dir_all(d.path().join("generated/x")).unwrap();
        std::fs::write(d.path().join("generated/x/pnpm-lock.yaml"), "").unwrap();
        crate::git::run_ok(d.path(), &["add", "-f", "generated/x/pnpm-lock.yaml"]).unwrap();
        std::fs::create_dir_all(d.path().join("scratch")).unwrap();
        std::fs::write(d.path().join("scratch/yarn.lock"), "").unwrap();
        assert_eq!(nested_projects(d.path()), ["site"]);
    }

    #[test]
    fn a_submodule_is_not_walked() {
        let sub = tracked(&[("pnpm-lock.yaml", "")]);
        crate::git::run_ok(
            sub.path(),
            &[
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@t",
                "-c",
                "commit.gpgsign=false",
                "commit",
                "-qm",
                "x",
            ],
        )
        .unwrap();
        let d = tracked(&[("pnpm-lock.yaml", "")]);
        let url = sub.path().to_str().unwrap();
        crate::git::run_ok(
            d.path(),
            &[
                "-c",
                "protocol.file.allow=always",
                "submodule",
                "add",
                "-q",
                url,
                "vendored",
            ],
        )
        .unwrap();
        assert!(d.path().join("vendored/pnpm-lock.yaml").exists());
        assert!(nested_projects(d.path()).is_empty());
    }

    #[test]
    fn workspace_members_are_installed_by_their_workspace() {
        let d = tracked(&[
            // cal.com: a stray bun.lock in a yarn workspace's package.
            ("yarn.lock", ""),
            (
                "package.json",
                r#"{"workspaces": ["apps/*", "packages/embeds/*"]}"#,
            ),
            ("packages/embeds/embed-core/bun.lock", ""),
            // Outside the globs: a project of its own.
            ("tools/site/yarn.lock", ""),
            // pnpm, with a negated entry that keeps one out.
            ("web/pnpm-lock.yaml", ""),
            (
                "web/pnpm-workspace.yaml",
                "packages: ['apps/**', '!apps/legacy']\n",
            ),
            ("web/apps/shop/pnpm-lock.yaml", ""),
            ("web/apps/legacy/pnpm-lock.yaml", ""),
            // cargo, uv and go.work.
            ("Cargo.lock", ""),
            (
                "Cargo.toml",
                "[workspace]\nmembers = [\"crates/*\"]\nexclude = [\"crates/solo\"]\n",
            ),
            ("crates/a/Cargo.lock", ""),
            ("crates/solo/Cargo.lock", ""),
            ("py/uv.lock", ""),
            (
                "py/pyproject.toml",
                "[tool.uv.workspace]\nmembers = [\"libs/*\"]\n",
            ),
            ("py/libs/core/uv.lock", ""),
            ("go.work", "go 1.22\n\nuse (\n\t./svc/api // the API\n)\n"),
            ("go.mod", "module x\n"),
            ("go.sum", ""),
            ("svc/api/go.mod", "module y\n"),
            ("svc/api/go.sum", ""),
        ]);
        let p = plan(d.path(), DEFAULT_NESTED_INSTALLS);
        let members: Vec<(&str, &str)> = p
            .members
            .iter()
            .map(|m| (m.dir.as_str(), m.workspace.as_str()))
            .collect();
        assert_eq!(
            members,
            [
                ("crates/a", ""),
                ("packages/embeds/embed-core", ""),
                ("py/libs/core", "py"),
                ("svc/api", ""),
                ("web/apps/shop", "web"),
            ]
        );
        assert_eq!(p.installs, ["py", "tools/site", "web", "web/apps/legacy"]);
        assert_eq!(p.builds, ["crates/solo"]);
        let note = p.notes.iter().find(|n| !n.warn).unwrap();
        assert!(note.dirs.contains(&"web/apps/shop (web)".to_string()), "{note:?}");
    }

    #[test]
    fn a_lockfile_with_no_workspace_above_is_a_project() {
        // A workspace file with no lockfile of its family: nothing installs
        // the dir, so it stays a project of its own.
        let d = tracked(&[
            ("package.json", r#"{"workspaces": ["apps/*"]}"#),
            ("apps/web/pnpm-lock.yaml", ""),
        ]);
        assert_eq!(plan(d.path(), DEFAULT_NESTED_INSTALLS).installs, ["apps/web"]);
    }

    #[test]
    fn javascript_installs_run_after_the_others() {
        // livebook: assets/ imports deps/phoenix, which `mix deps.get` makes.
        let d = tracked(&[
            ("mix.exs", "defmodule X.MixProject do\nend\n"),
            ("mix.lock", "%{}\n"),
            ("assets/bun.lock", ""),
            ("composer.lock", ""),
            ("package-lock.json", ""),
        ]);
        let names = names_of(d.path());
        let at = |n: &str| {
            names
                .iter()
                .position(|x| x == n)
                .unwrap_or_else(|| panic!("{n}: {names:?}"))
        };
        assert!(at("mix") < at("bun-assets"), "{names:?}");
        assert!(at("composer") < at("npm"), "{names:?}");
    }

    #[test]
    fn the_cap_names_every_project_it_leaves_out() {
        let mut files: Vec<(String, &str)> = vec![("pnpm-lock.yaml".into(), "")];
        for i in 0..5 {
            files.push((format!("apps/a{i}/deep/web/pnpm-lock.yaml"), ""));
        }
        let refs: Vec<(&str, &str)> = files.iter().map(|(f, b)| (f.as_str(), *b)).collect();
        let d = tracked(&refs);
        let p = plan(d.path(), 4);
        assert!(p.installs.is_empty());
        assert_eq!(p.notes.len(), 1);
        assert!(p.notes[0].warn);
        assert_eq!(
            p.notes[0].what,
            "js: 5 nested projects, more than nested_installs (4), so none get installed"
        );
        assert_eq!(p.notes[0].dirs.len(), 5, "every one is named");
        assert!(plan(d.path(), 5).notes.is_empty());
    }

    #[test]
    fn pnpm_projects_with_a_lockfile_pnpm_cant_read_are_left_out() {
        let files = |root_pm: &str| {
            tracked(&[
                ("package.json", root_pm),
                ("pnpm-lock.yaml", "lockfileVersion: '9.0'\n"),
                ("old/pnpm-lock.yaml", "---\nlockfileVersion: \"6.0\"\n"),
                ("new/pnpm-lock.yaml", "lockfileVersion: '9.0'\n"),
                // Its own packageManager picks pnpm 8, which reads v6.
                ("pinned/package.json", r#"{"packageManager": "pnpm@8.15.9"}"#),
                ("pinned/pnpm-lock.yaml", "lockfileVersion: '6.0'\n"),
            ])
        };
        let d = files(r#"{"packageManager": "pnpm@10.12.1+sha512.abc"}"#);
        let p = plan(d.path(), DEFAULT_NESTED_INSTALLS);
        assert_eq!(p.installs, ["new", "pinned"]);
        assert_eq!(p.unreadable_locks, ["old"]);
        assert_eq!(p.skipped(), ["old"]);
        let note = p.notes.iter().find(|n| n.warn).unwrap();
        assert_eq!(note.dirs, ["old (lockfile v6, pnpm 10 reads v9)"]);
        assert!(!names_of(d.path()).contains(&"pnpm-old".to_string()));

        // Which pnpm runs is unknown: nothing is skipped, a failing warm only warns.
        let d = files("{}");
        assert_eq!(
            plan(d.path(), DEFAULT_NESTED_INSTALLS).installs,
            ["new", "old", "pinned"]
        );
    }

    #[test]
    fn lockfile_versions() {
        assert_eq!(lock_major("lockfileVersion: '9.0'\n"), Some(9));
        assert_eq!(lock_major("---\nlockfileVersion: \"6.0\"\n"), Some(6));
        assert_eq!(lock_major("lockfileVersion: 5.4\n"), Some(5));
        assert_eq!(lock_major(""), None);
    }

    /// The JS and Python lockfiles of Railway's monorepo, as of 2026-11.
    #[test]
    fn a_monorepo_like_railways() {
        let d = tracked(&[
            ("pnpm-lock.yaml", ""),
            (
                "pnpm-workspace.yaml",
                "packages:\n  - \"common/javascript/*\"\n  - \".common/*\"\n  - \"packages/*\"\n  - \"!packages/railyard\"\n  - \"!packages/railops\"\n  - \"!packages/mobile-app\"\n  - \"!packages/lookout\"\n  - \"!packages/bots\"\n  - \"!packages/roundhouse\"\n",
            ),
            (".buildkite/deno.lock", ""),
            (".cdk8s/package-lock.json", ""),
            ("nix/protoc-gen-connect-es/package-lock.json", ""),
            ("nix/protoc-gen-connect-query/package-lock.json", ""),
            ("nix/protoc-gen-es/package-lock.json", ""),
            ("packages/_common/ansible/uv.lock", ""),
            (
                "packages/_common/go/balise/internal/handlers/console/frontend/pnpm-lock.yaml",
                "",
            ),
            (
                "packages/_common/go/vulncheck/testdata/bun-vulnerable/bun.lockb",
                "",
            ),
            (
                "packages/_common/go/vulncheck/testdata/monorepo/pnpm-lock.yaml",
                "",
            ),
            (
                "packages/_common/go/vulncheck/testdata/npm-lock-v3-patched/package-lock.json",
                "",
            ),
            (
                "packages/_common/go/vulncheck/testdata/npm-lock-v3-vulnerable/package-lock.json",
                "",
            ),
            (
                "packages/_common/go/vulncheck/testdata/pnpm-vulnerable/pnpm-lock.yaml",
                "",
            ),
            (
                "packages/_common/go/vulncheck/testdata/yarn-berry-vulnerable/yarn.lock",
                "",
            ),
            (
                "packages/_common/go/vulncheck/testdata/yarn-classic-vulnerable/yarn.lock",
                "",
            ),
            ("packages/bots/pnpm-lock.yaml", ""),
            ("packages/depot/deploy/vm-provisioning/deno.lock", ""),
            (
                "packages/express-agent/scripts/agent-e2e/fixtures/java-subdir/service/pom.xml",
                "",
            ),
            (
                "packages/express-agent/scripts/agent-e2e/fixtures/node-pnpm-standalone/pnpm-lock.yaml",
                "",
            ),
            (
                "packages/express-agent/scripts/agent-e2e/fixtures/node-pnpm/pnpm-lock.yaml",
                "",
            ),
            ("packages/lookout/pnpm-lock.yaml", ""),
            ("packages/metal-netops/uv.lock", ""),
            ("packages/mobile-app/pnpm-lock.yaml", ""),
            ("packages/nosgarten/uv.lock", ""),
            ("packages/raildev/clients/web-ui/bun.lock", ""),
            ("packages/railops/bun.lockb", ""),
            ("packages/railyard/pnpm-lock.yaml", ""),
            ("packages/rbs/bench/deno.lock", ""),
            ("packages/roundhouse/pnpm-lock.yaml", ""),
            ("packages/scylladb/manager-ui/web/pnpm-lock.yaml", ""),
            (
                "packages/storage/scripts/ceph-to-zfs-migration/pnpm-lock.yaml",
                "",
            ),
            ("packages/vm-conformance/ui/pnpm-lock.yaml", ""),
        ]);
        let p = plan(d.path(), DEFAULT_NESTED_INSTALLS);
        assert_eq!(
            p.installs,
            [
                ".buildkite",
                ".cdk8s",
                "nix/protoc-gen-connect-es",
                "nix/protoc-gen-connect-query",
                "nix/protoc-gen-es",
                "packages/_common/ansible",
                "packages/_common/go/balise/internal/handlers/console/frontend",
                "packages/bots",
                "packages/depot/deploy/vm-provisioning",
                "packages/lookout",
                "packages/metal-netops",
                "packages/mobile-app",
                "packages/nosgarten",
                "packages/raildev/clients/web-ui",
                "packages/railops",
                "packages/railyard",
                "packages/rbs/bench",
                "packages/roundhouse",
                "packages/scylladb/manager-ui/web",
                "packages/storage/scripts/ceph-to-zfs-migration",
                "packages/vm-conformance/ui",
            ]
        );
        assert!(p.notes.is_empty(), "{:?}", p.notes);
        // At the old default of 10, the 18 JS projects would all be left out, and said so.
        let old = plan(d.path(), 10);
        assert_eq!(old.installs.len(), 3, "the uv ones");
        assert_eq!(old.notes[0].dirs.len(), 18);
    }

    #[test]
    fn workspace_globs() {
        assert!(glob_match("packages/*", "packages/ui"));
        assert!(!glob_match("packages/*", "packages/ui/web"));
        assert!(glob_match("packages/**", "packages/ui/web"));
        assert!(glob_match("apps/**/web", "apps/web"));
        assert!(glob_match("./apps/w?b", "apps/web"));
        assert!(glob_match("packages/embed-*", "packages/embed-core"));
        assert!(!glob_match("packages/embed-*", "packages/core"));
        assert_eq!(
            yaml_list(
                "# c\npackages:\n- a/*\n  - \"b/**\" # comment\n  - '!b/x'\nother:\n  - z\n",
                "packages"
            ),
            ["a/*", "b/**", "!b/x"]
        );
        assert_eq!(yaml_list("packages: [\"a/*\", 'b']\n", "packages"), ["a/*", "b"]);
        assert_eq!(
            go_work_uses("use ./one\nuse (\n  ./two\n  \"./three\"\n)\n"),
            ["./one", "./two", "./three"]
        );
    }

    /// One walk of git's index: a repo the size of Railway's monorepo (36k
    /// files, 160 lockfiles) is detected in well under a second.
    #[test]
    fn detection_stays_fast_on_a_large_repo() {
        let d = tempfile::tempdir().unwrap();
        let r = d.path();
        crate::git::run_ok(r, &["init", "-q"]).unwrap();
        // Index entries need no files on disk: only lockfiles are read.
        let empty = "e69de29bb2d1d6434b8b29ae775ad8c2e48c5391";
        let mut info = String::new();
        let mut locks = vec![];
        for i in 0..36_000 {
            info.push_str(&format!(
                "100644 {empty}\tpkg{}/src/m{}/file{i}.ts\n",
                i % 300,
                i % 40
            ));
        }
        for i in 0..160 {
            let f = match i % 4 {
                0 => format!("services/s{i}/internal/web/pnpm-lock.yaml"),
                1 => format!("services/s{i}/go.sum"),
                2 => format!("tools/t{i}/testdata/case/yarn.lock"),
                _ => format!("apps/a{i}/ui/node_modules/x/package-lock.json"),
            };
            info.push_str(&format!("100644 {empty}\t{f}\n"));
            locks.push(f);
        }
        let mut child = std::process::Command::new(crate::git::bin())
            .arg("-C")
            .arg(r)
            .args(["update-index", "--add", "--index-info"])
            .stdin(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        use std::io::Write;
        child.stdin.take().unwrap().write_all(info.as_bytes()).unwrap();
        assert!(child.wait().unwrap().success());
        for f in &locks {
            std::fs::create_dir_all(r.join(f).parent().unwrap()).unwrap();
            std::fs::write(r.join(f), "").unwrap();
        }
        std::fs::write(r.join("pnpm-lock.yaml"), "").unwrap();
        let t = std::time::Instant::now();
        let p = plan(r, 100);
        let took = t.elapsed();
        eprintln!(
            "detected {} nested projects among 36k files in {took:?}",
            p.installs.len()
        );
        assert_eq!(
            p.installs.len(),
            40,
            "pnpm ones; testdata and node_modules left out"
        );
        assert!(took < std::time::Duration::from_secs(2), "{took:?}");
    }

    #[test]
    fn empty_repo_has_no_steps() {
        let d = tempfile::tempdir().unwrap();
        assert!(steps(d.path(), DEFAULT_NESTED_INSTALLS).is_empty());
    }
}
