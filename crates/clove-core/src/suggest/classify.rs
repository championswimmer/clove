//! Which commands prepare a checkout (installs, builds, codegen), and which
//! errors say something it needed was missing.

use super::shell;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Install,
    Codegen,
    Build,
}

/// A command that prepares a checkout, as a step would run it.
#[derive(Debug, Clone, PartialEq)]
pub struct Setup {
    pub kind: Kind,
    /// A folder its own flags point at (`pnpm -C x`, `npm --prefix x`).
    pub sub_dir: Option<String>,
    /// Without environment assignments, wrappers, redirections or dir flags.
    pub words: Vec<String>,
    /// Two runs with the same key do the same thing: flags that only change
    /// how it reports or caches are dropped, launchers made the same.
    pub key: String,
    /// What it does, whatever its arguments: `prisma generate`, `pnpm install`.
    pub family: String,
}

impl Setup {
    pub fn command(&self) -> String {
        shell::join(&self.words)
    }
}

/// Flags that don't change what a command produces.
const COSMETIC: &[&str] = &[
    "--frozen-lockfile",
    "--no-frozen-lockfile",
    "--prefer-offline",
    "--offline",
    "--silent",
    "-s",
    "--quiet",
    "-q",
    "--no-color",
    "--color",
    "--yes",
    "-y",
    "--verbose",
    "--progress=false",
    "--no-progress",
    "--no-audit",
    "--no-fund",
    "--immutable",
];

const VALUE_FLAGS: &[&str] = &[
    "--filter",
    "-F",
    "--dir",
    "-C",
    "--prefix",
    "--cwd",
    "--reporter",
    "--loglevel",
    "--workspace",
    "--schema",
    "--config",
    "--manifest-path",
    "-p",
    "--package",
    "-t",
    "--target",
];

const JS_PMS: &[&str] = &["pnpm", "npm", "yarn", "bun"];

/// What `words` does to a checkout, if it prepares one.
pub fn setup(words: &[String]) -> Option<Setup> {
    let mut w = strip_wrappers(words);
    if w.is_empty() {
        return None;
    }
    if w.iter()
        .any(|x| x == "--help" || x == "-h" || x == "--version" || x == "--dry-run")
    {
        return None;
    }
    // `pnpm --filter "$pkg^..." build`: a loop's variable, not a command to repeat.
    if w.iter().any(|x| x.contains('$') || x.contains('`')) {
        return None;
    }
    w[0] = base(&w[0]).to_string();
    let sub_dir = take_dir(&mut w);
    let tool = w[0].clone();
    let rest: Vec<String> = w[1..].to_vec();
    let (kind, family, key_words) = if JS_PMS.contains(&tool.as_str()) {
        js(&tool, &rest)?
    } else if matches!(tool.as_str(), "npx" | "bunx") {
        let (bin, args) = first_positional(&rest)?;
        let (kind, family) = bin_kind(&bin, &args)?;
        (kind, family, with(&bin, &args))
    } else {
        other(&tool, &rest)?
    };
    let mut key = key_words
        .iter()
        .filter(|x| !is_cosmetic(x))
        .cloned()
        .collect::<Vec<_>>()
        .join(" ");
    let mut family = family;
    // `pnpm --filter "app^..." build` and `turbo run build --filter=app^...`
    // build the same packages: the filter is what they do.
    if kind != Kind::Install
        && let Some(f) = filter_of(&w)
    {
        let task = if kind == Kind::Build { "build" } else { "generate" };
        // `@railway/backboard^...` and `backboard^...` name the same package.
        let f = match f.split_once('/') {
            Some((scope, rest)) if scope.starts_with('@') => rest.to_string(),
            _ => f,
        };
        family = format!("{task} {f}");
        key = family.clone();
    }
    Some(Setup {
        kind,
        sub_dir,
        words: w,
        key,
        family,
    })
}

/// The workspace filter a command names: `--filter x`, `-F x`, `--filter=x`.
pub fn filter_of(words: &[String]) -> Option<String> {
    let i = words.iter().position(|w| w == "--filter" || w == "-F");
    i.and_then(|i| words.get(i + 1).cloned()).or_else(|| {
        words
            .iter()
            .find_map(|w| w.strip_prefix("--filter=").map(str::to_string))
    })
}

/// The generator a codegen command runs, when it names one.
pub fn generator(command: &str) -> Option<&'static str> {
    ["prisma", "graphql", "proto", "buf", "sqlc", "openapi", "orval"]
        .into_iter()
        .find(|g| command.contains(g))
}

fn is_cosmetic(w: &str) -> bool {
    COSMETIC.contains(&w) || w.starts_with("--reporter=") || w.starts_with("--loglevel=")
}

/// `./node_modules/.bin/prisma` -> `prisma`.
fn base(w: &str) -> &str {
    w.rsplit('/').next().unwrap_or(w)
}

fn with(first: &str, rest: &[String]) -> Vec<String> {
    std::iter::once(first.to_string())
        .chain(rest.iter().cloned())
        .collect()
}

/// Drops `A=b` assignments and `env`, `time`, `timeout 600`, `mise exec --`,
/// `direnv exec .` in front of the command.
fn strip_wrappers(words: &[String]) -> Vec<String> {
    let mut i = 0;
    loop {
        let Some(w) = words.get(i) else { return vec![] };
        let assignment = w
            .split_once('=')
            .is_some_and(|(k, _)| !k.is_empty() && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'));
        match w.as_str() {
            _ if assignment => i += 1,
            "env" | "time" | "command" | "nice" | "nohup" => i += 1,
            "timeout" | "gtimeout" => {
                i += 1;
                while words.get(i).is_some_and(|x| x.starts_with('-')) {
                    i += 1;
                }
                i += 1;
            }
            "mise" | "direnv" if words.get(i + 1).is_some_and(|x| x == "exec") => {
                let end = words[i..].iter().position(|x| x == "--");
                i = match (w.as_str(), end) {
                    (_, Some(e)) => i + e + 1,
                    ("direnv", None) => i + 3,
                    _ => return vec![],
                };
            }
            _ => return words[i..].to_vec(),
        }
    }
}

/// Takes out `-C dir`, `--dir dir`, `--prefix dir`, `--cwd dir` (and their
/// `=` forms) of package managers and make; returns the folder.
fn take_dir(w: &mut Vec<String>) -> Option<String> {
    let flags: &[&str] = match base(&w[0]) {
        "pnpm" => &["-C", "--dir"],
        "npm" => &["--prefix", "-C"],
        "yarn" | "bun" => &["--cwd"],
        "make" | "just" => &["-C"],
        _ => return None,
    };
    let mut i = 1;
    while i < w.len() {
        if flags.contains(&w[i].as_str()) && i + 1 < w.len() {
            let d = w.remove(i + 1);
            w.remove(i);
            return Some(d);
        }
        if let Some((f, d)) = w[i].split_once('=')
            && flags.contains(&f)
        {
            let d = d.to_string();
            w.remove(i);
            return Some(d);
        }
        i += 1;
    }
    None
}

/// The first word that isn't a flag (or a flag's value), and what follows it.
fn first_positional(rest: &[String]) -> Option<(String, Vec<String>)> {
    let mut i = 0;
    while i < rest.len() {
        let w = &rest[i];
        if VALUE_FLAGS.contains(&w.as_str()) {
            i += 2;
            continue;
        }
        if w.starts_with('-') {
            i += 1;
            continue;
        }
        return Some((w.clone(), rest[i + 1..].to_vec()));
    }
    None
}

fn positionals(rest: &[String]) -> Vec<String> {
    let mut out = vec![];
    let mut i = 0;
    while i < rest.len() {
        let w = &rest[i];
        if VALUE_FLAGS.contains(&w.as_str()) {
            i += 2;
            continue;
        }
        if !w.starts_with('-') {
            out.push(w.clone());
        }
        i += 1;
    }
    out
}

const PM_BUILTINS: &[&str] = &[
    "add",
    "remove",
    "rm",
    "update",
    "up",
    "upgrade",
    "outdated",
    "list",
    "ls",
    "why",
    "link",
    "unlink",
    "publish",
    "pack",
    "audit",
    "init",
    "create",
    "config",
    "store",
    "cache",
    "env",
    "test",
    "t",
    "start",
    "dev",
    "lint",
    "typecheck",
    "format",
    "fmt",
    "check",
    "x",
    "info",
    "view",
    "version",
    "help",
];

/// pnpm, npm, yarn and bun.
fn js(tool: &str, rest: &[String]) -> Option<(Kind, String, Vec<String>)> {
    let pos = positionals(rest);
    let sub = pos.first().map(String::as_str);
    let install = match tool {
        "npm" => matches!(sub, Some("install" | "i" | "ci")),
        "yarn" => matches!(sub, None | Some("install")),
        _ => matches!(sub, Some("install" | "i")),
    };
    if install {
        // `pnpm install foo` adds a dependency: that's a change, not setup.
        if pos.len() > 1 {
            return None;
        }
        let flags: Vec<String> = rest.iter().filter(|w| w.starts_with('-')).cloned().collect();
        return Some((
            Kind::Install,
            format!("{tool} install"),
            with(&format!("{tool} install"), &flags),
        ));
    }
    let sub = sub?;
    let (bin_or_script, args): (String, Vec<String>) = match sub {
        "exec" | "dlx" => {
            let i = rest.iter().position(|w| w == sub)?;
            let (b, a) = first_positional(&rest[i + 1..])?;
            let (kind, family) = bin_kind(&b, &a)?;
            return Some((kind, family, with(&b, &a)));
        }
        "run" | "run-script" => {
            let i = rest.iter().position(|w| w == sub)?;
            let (s, a) = first_positional(&rest[i + 1..])?;
            (s, a)
        }
        _ if PM_BUILTINS.contains(&sub) => return None,
        _ => {
            let i = rest.iter().position(|w| w == sub)?;
            // `pnpm prisma generate` runs the binary when no script has its name.
            if tool != "npm"
                && let Some((kind, family)) = bin_kind(sub, &rest[i + 1..])
            {
                return Some((kind, family, with(sub, &rest[i + 1..])));
            }
            if tool == "npm" {
                return None;
            }
            (sub.to_string(), rest[i + 1..].to_vec())
        }
    };
    let kind = script_kind(&bin_or_script)?;
    // The filter (`--filter "@r/app^..."`) is what the build covers.
    let mut key = vec![format!("{tool} run {bin_or_script}")];
    let mut i = 0;
    while i < rest.len() {
        if matches!(rest[i].as_str(), "--filter" | "-F") && i + 1 < rest.len() {
            key.push(format!("--filter={}", rest[i + 1]));
            i += 1;
        } else if rest[i].starts_with("--filter=") || matches!(rest[i].as_str(), "-r" | "--recursive" | "-w")
        {
            key.push(rest[i].clone());
        }
        i += 1;
    }
    key.extend(args.iter().filter(|a| !a.starts_with('-')).cloned());
    Some((kind, format!("{tool} run {bin_or_script}"), key))
}

/// A package.json script, by its name.
fn script_kind(name: &str) -> Option<Kind> {
    let n = name.to_ascii_lowercase();
    let gen_words = ["generate", "codegen", "prisma", "proto", "graphql", "gql"];
    if n == "gen" || n.starts_with("gen:") || n.ends_with(":gen") || gen_words.iter().any(|g| n.contains(g)) {
        return Some(Kind::Codegen);
    }
    let build = n == "build"
        || n.starts_with("build:")
        || n.starts_with("build-")
        || n.ends_with(":build")
        || n.ends_with("-build")
        || matches!(n.as_str(), "compile" | "prepare" | "bootstrap" | "postinstall");
    build.then_some(Kind::Build)
}

/// A binary run through a package manager or directly.
fn bin_kind(bin: &str, args: &[String]) -> Option<(Kind, String)> {
    let bin = base(bin);
    let pos = positionals(args);
    let first = pos.first().map(String::as_str);
    let codegen = |f: &str| Some((Kind::Codegen, f.to_string()));
    match (bin, first) {
        ("prisma", Some("generate")) => codegen("prisma generate"),
        ("graphql-codegen" | "gql-gen" | "graphql-code-generator", _) => codegen("graphql-codegen"),
        ("buf", Some("generate")) => codegen("buf generate"),
        ("protoc", _) => codegen("protoc"),
        ("sqlc", Some("generate")) => codegen("sqlc generate"),
        ("orval" | "openapi-typescript" | "panda", _) => codegen(bin),
        ("openapi-generator" | "openapi-generator-cli", Some("generate")) => codegen("openapi-generator"),
        ("svelte-kit", Some("sync")) => codegen("svelte-kit sync"),
        ("nuxi" | "nuxt", Some("prepare")) => codegen("nuxt prepare"),
        ("astro", Some("sync")) => codegen("astro sync"),
        ("tsc", _) if args.iter().any(|a| a == "-b" || a == "--build") => {
            Some((Kind::Build, "tsc --build".into()))
        }
        ("turbo", Some(t)) => {
            let task = if t == "run" { pos.get(1)?.as_str() } else { t };
            script_kind(task).map(|k| (k, format!("turbo {task}")))
        }
        ("nx", _) => {
            let task = args
                .iter()
                .position(|a| a == "-t" || a == "--target")
                .and_then(|i| args.get(i + 1))
                .map(String::as_str)
                .or(first)?;
            script_kind(task).map(|k| (k, format!("nx {task}")))
        }
        _ => None,
    }
}

/// Everything that isn't a JavaScript package manager.
fn other(tool: &str, rest: &[String]) -> Option<(Kind, String, Vec<String>)> {
    let pos = positionals(rest);
    let first = pos.first().map(String::as_str);
    let all = || with(tool, rest);
    let fam = |f: &str| f.to_string();
    let (kind, family) = match (tool, first) {
        ("go", Some("generate")) => (Kind::Codegen, fam("go generate")),
        ("go", Some("mod")) if pos.get(1).is_some_and(|s| s == "download") => {
            (Kind::Install, fam("go mod download"))
        }
        ("cargo", Some("build")) => (Kind::Build, fam("cargo build")),
        ("cargo", Some("fetch")) => (Kind::Install, fam("cargo fetch")),
        ("uv", Some("sync")) => (Kind::Install, fam("uv sync")),
        ("uv", Some("pip")) if pos.get(1).is_some_and(|s| s == "install") && pip_setup(rest) => {
            (Kind::Install, fam("pip install"))
        }
        ("pip" | "pip3", Some("install")) if pip_setup(rest) => (Kind::Install, fam("pip install")),
        ("python" | "python3", _)
            if rest.starts_with(&["-m".to_string(), "pip".to_string(), "install".to_string()])
                && pip_setup(rest) =>
        {
            (Kind::Install, fam("pip install"))
        }
        ("poetry", Some("install")) => (Kind::Install, fam("poetry install")),
        ("pipenv", Some("install")) if pos.len() == 1 => (Kind::Install, fam("pipenv install")),
        ("bundle", None | Some("install")) => (Kind::Install, fam("bundle install")),
        ("composer", Some("install")) => (Kind::Install, fam("composer install")),
        ("mix", Some("deps.get")) => (Kind::Install, fam("mix deps.get")),
        ("pod", Some("install")) => (Kind::Install, fam("pod install")),
        ("dotnet", Some("restore")) => (Kind::Install, fam("dotnet restore")),
        ("make" | "just", Some(t)) => {
            let t = t.to_ascii_lowercase();
            let kind = if ["gen", "generate", "codegen", "proto", "protos", "generated"]
                .iter()
                .any(|g| t == *g || t.starts_with(&format!("{g}-")) || t.ends_with(&format!("-{g}")))
            {
                Kind::Codegen
            } else if ["deps", "setup", "bootstrap", "install", "vendor"].contains(&t.as_str()) {
                Kind::Install
            } else {
                return None;
            };
            (kind, format!("{tool} {t}"))
        }
        _ => {
            let (kind, family) = bin_kind(tool, rest)?;
            return Some((kind, family, all()));
        }
    };
    Some((kind, family, all()))
}

/// `pip install -r requirements.txt` or `-e .`: the project's own
/// dependencies, not one package picked by hand.
fn pip_setup(rest: &[String]) -> bool {
    rest.iter()
        .any(|w| matches!(w.as_str(), "-r" | "--requirement" | "-e" | "--editable") || w.starts_with("-r"))
}

// ---- errors ------------------------------------------------------------------

/// The line of a command's output that says something a checkout should
/// have had is missing: a module or package that doesn't resolve, a client
/// to generate, a tool its dependencies install.
pub fn missing_artifact(output: &str) -> Option<String> {
    output.lines().find_map(|l| {
        let t = l.trim();
        is_missing(t).then(|| super::one_line(t, 160))
    })
}

/// Whether `setup` can fix the error on `line`: a missing Python module
/// takes a Python install, a missing gem a Bundler one; the rest (modules,
/// packages, generated clients) anything but those.
pub fn fits(line: &str, setup: &Setup) -> bool {
    let py = ["uv sync", "pip install", "poetry install", "pipenv install"].contains(&setup.family.as_str());
    let rb = setup.family == "bundle install";
    if line.contains("No module named") || line.contains("ModuleNotFoundError") {
        py
    } else if line.contains("cannot load such file")
        || line.contains("Could not find gem")
        || line.contains("bundle install")
    {
        rb
    } else {
        !py && !rb
    }
}

/// Binaries a project's own dependencies provide: "command not found" for
/// one means an install didn't run.
const DEP_BINS: &[&str] = &[
    "vitest",
    "jest",
    "tsc",
    "turbo",
    "eslint",
    "prettier",
    "vite",
    "next",
    "prisma",
    "tsx",
    "ts-node",
    "biome",
    "nx",
    "webpack",
    "rollup",
    "esbuild",
    "mocha",
    "playwright",
    "astro",
    "nuxt",
    "svelte-kit",
    "pytest",
    "ruff",
    "mypy",
    "rspec",
    "rails",
    "rake",
];

fn is_missing(l: &str) -> bool {
    let has = |n: &str| l.contains(n);
    let lower = l.to_ascii_lowercase();
    if has("Cannot find module")
        || has("Cannot find package")
        || has("Failed to resolve import")
        || has("Failed to resolve entry")
        || has("Failed to load url")
        || has("ERR_MODULE_NOT_FOUND")
        || has("Module not found")
        || has("No module named")
        || has("cannot load such file")
        || has("Could not find gem")
        || has("did not initialize yet")
        || has("missing go.sum entry")
        || has("Could not resolve \"")
        || has("Could not resolve '")
    {
        return true;
    }
    if lower.contains("prisma generate")
        && [
            "please run",
            "did you run",
            "run `prisma generate`",
            "run \"prisma generate\"",
        ]
        .iter()
        .any(|p| lower.contains(p))
    {
        return true;
    }
    if lower.contains("bundle install") && lower.contains("run") {
        return true;
    }
    if has("ENOENT")
        && [
            "dist/",
            "/generated",
            "generated/",
            "node_modules",
            ".prisma",
            "/gen/",
        ]
        .iter()
        .any(|p| l.contains(p))
    {
        return true;
    }
    if (has("node_modules") || has("dist")) && (lower.contains("missing") || lower.contains("not found")) {
        return lower.contains("node_modules missing")
            || lower.contains("node_modules not found")
            || lower.contains("dist not found");
    }
    if let Some(bin) = not_found_command(l) {
        return DEP_BINS.contains(&bin);
    }
    false
}

/// `sh: vitest: command not found` or `zsh: command not found: vitest`.
fn not_found_command(l: &str) -> Option<&str> {
    if let Some(rest) = l.split("command not found: ").nth(1) {
        return rest.split_whitespace().next();
    }
    let head = l.strip_suffix(": command not found")?;
    head.rsplit(": ").next().map(str::trim)
}

/// Whether a tool result says its command failed.
pub fn failed(error: bool, output: &str) -> bool {
    if error {
        return true;
    }
    let head = output.trim_start();
    let code = |rest: &str| {
        rest.trim_start()
            .split(|c: char| !c.is_ascii_digit())
            .next()
            .and_then(|n| n.parse::<i32>().ok())
            .is_some_and(|n| n != 0)
    };
    for pre in [
        "Exit code ",
        "Exit code: ",
        "exit code: ",
        "Process exited with code ",
    ] {
        if let Some(i) = head.find(pre)
            && i < 400
            && code(&head[i + pre.len()..])
        {
            return true;
        }
    }
    if let Some(i) = head.find("\"exit_code\":")
        && code(&head[i + "\"exit_code\":".len()..])
    {
        return true;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(cmd: &str) -> Option<Setup> {
        setup(&shell::words(cmd))
    }

    fn key(cmd: &str) -> Option<String> {
        s(cmd).map(|x| x.key)
    }

    #[test]
    fn installs_are_setup_but_adding_a_package_is_not() {
        assert_eq!(
            key("pnpm install --frozen-lockfile").as_deref(),
            Some("pnpm install")
        );
        assert_eq!(key("pnpm i").as_deref(), Some("pnpm install"));
        assert_eq!(
            key("CI=1 pnpm install --ignore-workspace --frozen-lockfile").as_deref(),
            Some("pnpm install --ignore-workspace")
        );
        assert_eq!(key("npm ci").as_deref(), Some("npm install"));
        assert_eq!(key("yarn").as_deref(), Some("yarn install"));
        assert!(s("pnpm install zod").is_none());
        assert!(s("pnpm add -D vitest").is_none());
        assert!(s("pip install requests").is_none());
        assert_eq!(key("uv sync").as_deref(), Some("uv sync"));
        assert_eq!(key("bundle install").as_deref(), Some("bundle install"));
    }

    #[test]
    fn launchers_and_dirs_are_normalized() {
        for c in [
            "npx prisma generate",
            "pnpm exec prisma generate",
            "pnpm prisma generate",
            "./node_modules/.bin/prisma generate",
        ] {
            let x = s(c).unwrap();
            assert_eq!(
                (x.kind, x.family.as_str()),
                (Kind::Codegen, "prisma generate"),
                "{c}"
            );
            assert_eq!(x.key, "prisma generate", "{c}");
        }
        let x = s("npx prisma generate --schema prisma/secrets/schema.prisma").unwrap();
        assert_eq!(x.key, "prisma generate --schema prisma/secrets/schema.prisma");
        let x = s("pnpm -C packages/frontend install").unwrap();
        assert_eq!(x.sub_dir.as_deref(), Some("packages/frontend"));
        assert_eq!(x.command(), "pnpm install");
        let x = s("timeout 600 mise exec -- pnpm i").unwrap();
        assert_eq!(x.command(), "pnpm i");
    }

    #[test]
    fn workspace_builds_keep_their_filter() {
        let x = s(r#"pnpm --filter "@railway/backboard^..." build"#).unwrap();
        assert_eq!(x.kind, Kind::Build);
        assert_eq!(x.key, "build backboard^...");
        for c in [
            "pnpm turbo run build '--filter=@railway/backboard^...'",
            "npx turbo run build --filter=@railway/backboard^... --output-logs=errors-only",
            "pnpm exec turbo run build '--filter=backboard^...'",
        ] {
            assert_eq!(s(c).unwrap().family, "build backboard^...", "{c}");
        }
        assert_eq!(x.command(), "pnpm --filter '@railway/backboard^...' build");
        assert!(s(r#"pnpm --filter "$pkg^..." build"#).is_none());
        assert_eq!(s("pnpm run build").unwrap().kind, Kind::Build);
        assert_eq!(s("pnpm generate").unwrap().kind, Kind::Codegen);
        assert_eq!(s("turbo run build --filter=web").unwrap().kind, Kind::Build);
        assert_eq!(s("go generate ./...").unwrap().kind, Kind::Codegen);
        assert_eq!(s("make proto").unwrap().kind, Kind::Codegen);
        assert_eq!(s("tsc -b").unwrap().kind, Kind::Build);
    }

    #[test]
    fn everyday_commands_are_not_setup() {
        for c in [
            "pnpm test",
            "pnpm vitest run src/a.test.ts",
            "pnpm lint",
            "pnpm dev",
            "npm test",
            "cargo test",
            "cargo check",
            "go build ./...",
            "go test ./...",
            "tsc --noEmit",
            "git status",
            "make test",
            "pnpm install --help",
            "rg prisma",
        ] {
            assert!(s(c).is_none(), "{c}");
        }
    }

    #[test]
    fn missing_artifacts_are_recognized() {
        for l in [
            "Error: Failed to resolve import \"@railway/models\" from \"src/a.ts\". Does the file exist?",
            "src/a.ts(1,20): error TS2307: Cannot find module '@railway/models' or its corresponding type declarations.",
            "Error: Cannot find module '.prisma/client/default'",
            "@prisma/client did not initialize yet. Please run \"prisma generate\" and try to import it again.",
            "ModuleNotFoundError: No module named 'app'",
            "sh: vitest: command not found",
            "zsh: command not found: tsc",
            "Error: ENOENT: no such file or directory, open '/x/packages/models/dist/index.js'",
        ] {
            assert!(missing_artifact(l).is_some(), "{l}");
        }
        for l in [
            "+- **cal.com.** Detected: `yarn install` (its postinstall runs `prisma generate` and builds)",
            "zsh: command not found: rssh",
            "ssh: Could not resolve hostname raildev-1: nodename nor servname provided",
            "FAIL src/a.test.ts > adds",
            "AssertionError: expected 1 to be 2",
            "error[E0432]: unresolved import `crate::x`",
        ] {
            assert!(missing_artifact(l).is_none(), "{l}");
        }
    }

    #[test]
    fn a_fix_belongs_to_the_errors_ecosystem() {
        let py = s("uv sync").unwrap();
        let js = s("pnpm build").unwrap();
        let missing_py = "ModuleNotFoundError: No module named 'PIL'";
        assert!(fits(missing_py, &py) && !fits(missing_py, &js));
        let missing_js = "Error: Cannot find module '@r/models'";
        assert!(fits(missing_js, &js) && !fits(missing_js, &py));
    }

    #[test]
    fn failure_from_flags_and_exit_codes() {
        assert!(failed(true, ""));
        assert!(failed(false, "Exit code 1\nboom"));
        assert!(failed(false, "Process exited with code 2\nOutput:\n"));
        assert!(!failed(false, "Process exited with code 0\n"));
        assert!(!failed(false, "all good"));
    }
}
