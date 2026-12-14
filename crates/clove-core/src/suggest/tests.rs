//! Synthetic transcripts in each agent's format (testdata/): the gaps a
//! monorepo's fresh clones hit, the noise around them, and a command a
//! detected step already runs.

use super::*;
use crate::sessions::{SessionSource, claude, codex, pi};

fn place() -> Place {
    Place {
        clone_root: "/w/repo.clove".into(),
        repo: "repo".into(),
        home: "/home/me".into(),
    }
}

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("src/suggest/testdata")
        .join(name)
}

/// One fixture's observations, read the way `observe` reads a log.
fn read(src: &SessionSource, file: &str, session: &str, start: &str) -> Vec<Obs> {
    let who = Who {
        source: src.id,
        session,
        start,
    };
    let mut scan = Scan::default();
    let path = fixture(file);
    let end = scan
        .read(&path, 0, u64::MAX, src.conversation.unwrap(), &place(), &who)
        .unwrap();
    assert_eq!(end, std::fs::metadata(&path).unwrap().len());
    scan.obs
}

fn all_obs() -> Vec<Obs> {
    [
        read(
            &claude::SOURCE,
            "claude-feat-a.jsonl",
            "c-feat-a",
            "/w/repo.clove/feat-a/repo",
        ),
        read(
            &claude::SOURCE,
            "claude-feat-b.jsonl",
            "c-feat-b",
            "/w/repo.clove/feat-b/repo",
        ),
        read(
            &codex::SOURCE,
            "codex-feat-c.jsonl",
            "x-feat-c",
            "/w/repo.clove/feat-c/repo",
        ),
        read(
            &pi::SOURCE,
            "pi-feat-d.jsonl",
            "p-feat-d",
            "/w/repo.clove/feat-d/repo",
        ),
    ]
    .concat()
}

/// A main checkout with a pnpm workspace: backboard depends on models,
/// frontend lives outside the workspace with its own lockfile.
fn repo() -> tempfile::TempDir {
    let t = tempfile::tempdir().unwrap();
    let files = [
        ("pnpm-lock.yaml", ""),
        (
            "pnpm-workspace.yaml",
            "packages:\n  - 'packages/*'\n  - '!packages/frontend'\n",
        ),
        (
            "packages/backboard/package.json",
            r#"{"name":"@railway/backboard","dependencies":{"@railway/models":"workspace:*","zod":"3"}}"#,
        ),
        ("packages/models/package.json", r#"{"name":"@railway/models"}"#),
        ("packages/backboard/prisma/schema.prisma", ""),
        ("packages/backboard/prisma/secrets/schema.prisma", ""),
        ("packages/frontend/package.json", r#"{"name":"frontend"}"#),
        ("packages/frontend/pnpm-lock.yaml", ""),
    ];
    for (f, body) in files {
        let p = t.path().join(f);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, body).unwrap();
    }
    t
}

fn detected() -> Vec<Step> {
    vec![Step {
        name: "pnpm".into(),
        warm: Some("pnpm install --frozen-lockfile".into()),
        setup: Some("pnpm install --prefer-offline --frozen-lockfile".into()),
        watch: vec!["pnpm-lock.yaml".into()],
        ..Default::default()
    }]
}

#[test]
fn places_clones_and_resolves_folders() {
    let p = place();
    assert_eq!(
        p.locate("/w/repo.clove/feat-a/repo/packages/x"),
        Some(("feat-a".into(), "packages/x".into()))
    );
    assert_eq!(
        p.locate("/w/repo.clove/feat-a"),
        Some(("feat-a".into(), String::new()))
    );
    assert_eq!(p.locate("/w/repo.clove/.clove-spare/repo"), None);
    assert_eq!(p.locate("/w/repo/packages"), None);
    assert_eq!(p.resolve("/a/b", "../c/./d"), "/a/c/d");
    assert_eq!(p.resolve("/a", "~/x"), "/home/me/x");
}

#[test]
fn claude_fix_after_a_missing_module_is_confirmed() {
    let obs = read(
        &claude::SOURCE,
        "claude-feat-a.jsonl",
        "c-feat-a",
        "/w/repo.clove/feat-a/repo",
    );
    let cmds: Vec<(&str, &str, bool)> = obs
        .iter()
        .map(|o| (o.dir.as_str(), o.command.as_str(), o.early))
        .collect();
    assert_eq!(
        cmds,
        [
            ("", "pnpm install", true),
            ("packages/backboard", "npx prisma generate", true),
            ("", "make proto", true),
            ("", "pnpm --filter '@railway/backboard^...' build", false),
        ],
        "a later pnpm install and pnpm add are not setup"
    );
    let build = &obs[3];
    assert!(build.confirmed, "the failing vitest passed after it");
    assert!(
        build
            .error
            .as_deref()
            .is_some_and(|e| e.starts_with("Error: Failed to resolve import \"@railway/models\""))
    );
}

#[test]
fn codex_workdir_and_pi_session_folder_place_commands() {
    let c = read(
        &codex::SOURCE,
        "codex-feat-c.jsonl",
        "x-feat-c",
        "/w/repo.clove/feat-c/repo",
    );
    assert_eq!(c[0].dir, "packages/frontend");
    assert_eq!(c[0].error.as_deref(), Some("sh: vitest: command not found"));
    assert!(c[0].confirmed);
    assert!(
        c.iter().all(|o| o.family != "cargo build"),
        "cargo test is not setup"
    );
    let p = read(
        &pi::SOURCE,
        "pi-feat-d.jsonl",
        "p-feat-d",
        "/w/repo.clove/feat-d/repo",
    );
    let dirs: Vec<&str> = p.iter().map(|o| o.dir.as_str()).collect();
    assert_eq!(dirs, ["packages/frontend", "packages/backboard"]);
    assert!(p.iter().all(|o| o.early && o.source == "pi"));
}

#[test]
fn ranked_suggestions_for_the_monorepo_gaps() {
    let r = repo();
    let (s, covered) = suggest(&all_obs(), &detected(), r.path());
    let names: Vec<&str> = s.iter().map(|x| x.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "prisma-generate-packages-backboard",
            "pnpm-install-packages-frontend",
            "build-backboard-deps"
        ],
        "make proto ran in one clone only"
    );

    let prisma = &s[0];
    assert_eq!(
        prisma.step.warm.as_deref(),
        Some(
            "cd packages/backboard && npx prisma generate && npx prisma generate --schema prisma/secrets/schema.prisma"
        )
    );
    assert_eq!(prisma.step.watch, ["packages/backboard/prisma"]);
    assert_eq!(prisma.confidence, Confidence::High);
    assert_eq!(prisma.evidence.clones, ["feat-a", "feat-b", "feat-c", "feat-d"]);
    assert_eq!(prisma.scope, Scope::Team);

    let fe = &s[1];
    assert_eq!(
        fe.step.warm.as_deref(),
        Some("cd packages/frontend && pnpm install --ignore-workspace")
    );
    assert_eq!(
        fe.step.watch,
        [
            "packages/frontend/package.json",
            "packages/frontend/pnpm-lock.yaml"
        ]
    );
    assert_eq!(fe.evidence.errors[0].text, "sh: vitest: command not found");

    let build = &s[2];
    assert_eq!(build.kind, Kind::Build);
    assert_eq!(build.confidence, Confidence::High);
    assert_eq!(build.step.watch, ["packages/models", "pnpm-lock.yaml"]);
    assert!(
        build
            .toml
            .starts_with("[[add_step]]\nname = \"build-backboard-deps\""),
        "{}",
        build.toml
    );

    assert_eq!(covered.len(), 1);
    assert_eq!((covered[0].step.as_str(), covered[0].clones), ("pnpm", 2));
}

#[test]
fn a_log_read_in_pieces_gives_what_one_read_does() {
    let whole = read(
        &claude::SOURCE,
        "claude-feat-a.jsonl",
        "c-feat-a",
        "/w/repo.clove/feat-a/repo",
    );
    let text = std::fs::read_to_string(fixture("claude-feat-a.jsonl")).unwrap();
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let d = tempfile::tempdir().unwrap();
    let log = d.path().join("s.jsonl");
    let who = Who {
        source: "claude",
        session: "c-feat-a",
        start: "/w/repo.clove/feat-a/repo",
    };
    let reader = claude::SOURCE.conversation.unwrap();
    let mut scan = Scan::default();
    let mut offset = 0;
    // A cut between a call and its result, and one in the middle of a line.
    let half = lines.len() / 2 + 1;
    let head: String = lines[..half].concat();
    std::fs::write(&log, format!("{head}{}", &lines[half][..10])).unwrap();
    offset = scan.read(&log, offset, u64::MAX, reader, &place(), &who).unwrap();
    assert_eq!(offset, head.len() as u64, "a partial line waits");
    // Round-trips through the cache between reads.
    let mut scan: Scan = serde_json::from_str(&serde_json::to_string(&scan).unwrap()).unwrap();
    std::fs::write(&log, &text).unwrap();
    let mut budgeted = 0;
    while offset < text.len() as u64 {
        offset = scan.read(&log, offset, 1, reader, &place(), &who).unwrap();
        budgeted += 1;
    }
    assert!(budgeted > 1, "a small budget stops after a line");
    assert_eq!(scan.obs, whole);
}

#[test]
fn one_clone_is_not_enough() {
    let r = repo();
    let obs = read(
        &claude::SOURCE,
        "claude-feat-a.jsonl",
        "c-feat-a",
        "/w/repo.clove/feat-a/repo",
    );
    let (s, _) = suggest(&obs, &detected(), r.path());
    assert!(s.is_empty(), "{s:?}");
}

#[test]
fn a_configured_step_covers_its_command() {
    let r = repo();
    let mut steps = detected();
    steps.push(Step {
        name: "frontend".into(),
        warm: Some("cd packages/frontend && pnpm install --ignore-workspace --frozen-lockfile".into()),
        ..Default::default()
    });
    let (s, covered) = suggest(&all_obs(), &steps, r.path());
    assert!(s.iter().all(|x| x.dir != "packages/frontend"));
    assert!(covered.iter().any(|c| c.step == "frontend"));
}

#[test]
fn a_build_of_a_folder_of_packages_covers_a_filtered_build() {
    let r = repo();
    let mut steps = detected();
    steps.push(Step {
        name: "build-packages".into(),
        warm: Some(r#"pnpm --filter "./packages/*" build"#.into()),
        ..Default::default()
    });
    let (s, covered) = suggest(&all_obs(), &steps, r.path());
    assert!(s.iter().all(|x| x.kind != Kind::Build), "{s:?}");
    assert!(covered.iter().any(|c| c.step == "build-packages"));
}

#[test]
fn evidence_keeps_commands_and_error_lines_only() {
    let r = repo();
    let (s, _) = suggest(&all_obs(), &detected(), r.path());
    let json = serde_json::to_string(&s).unwrap();
    assert!(!json.contains("make the tests pass"), "no prompt text");
    assert!(!json.contains("Require stack"), "one error line, not the output");
}

#[test]
fn applying_appends_a_step_and_refuses_a_duplicate() {
    let d = tempfile::tempdir().unwrap();
    let path = d.path().join("repos/repo.toml");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, "# mine\nnested_installs = 4\n").unwrap();
    let step = Step {
        name: "x".into(),
        warm: Some("make gen".into()),
        ..Default::default()
    };
    add_step_to(&path, &step).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(
        text.starts_with("# mine\nnested_installs = 4\n\n[[add_step]]\nname = \"x\""),
        "{text}"
    );
    assert!(add_step_to(&path, &step).is_err());
}
