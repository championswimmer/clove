//! The clone lifecycle end to end through the plain-folder store
//! (`backend::dir`): init, new, rm, refresh, rewind, rename, fork, gc and
//! deinit, with real git but no disk images or root, so on Linux CI too.

use crate::backend::{Backend, dir};
use crate::events::Silent;
use crate::history::By;
use crate::repo::{CloneInfo, Clove};
use crate::{ForkOptions, NewOptions, RemoveOptions, RenameOptions, RewindOptions};
use std::path::Path;

fn git(dir: &Path, args: &[&str]) -> String {
    let out = crate::util::command("git")
        .args([
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .current_dir(dir)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

fn commit(root: &Path, file: &str, body: &str) {
    std::fs::write(root.join(file), body).unwrap();
    git(root, &["add", "."]);
    git(root, &["commit", "-qm", file]);
}

/// A repo with one commit on main and its golden image; state and clones in
/// a temp dir, and none of the user's steps, env or spare.
fn repo() -> (tempfile::TempDir, Clove) {
    dir::use_on_this_thread();
    let t = tempfile::tempdir().unwrap();
    // As git records them: macOS temp dirs sit behind a symlink.
    let tmp = t.path().canonicalize().unwrap();
    let root = tmp.join("app");
    std::fs::create_dir_all(&root).unwrap();
    git(&root, &["init", "-q", "-b", "main"]);
    commit(&root, "README", "one\n");
    let mut c = Clove::open(&root).unwrap();
    c.state = tmp.join("state");
    c.config.clone_root = tmp.join("app.clove");
    c.config.base = "main".into();
    c.config.steps = vec![];
    c.config.env.clear();
    c.config.fetch = false;
    c.config.spare = false;
    c.config.copy = Some(vec![]);
    c.config.trash.keep_secs = 7 * 86_400;
    c.init(&Silent).unwrap();
    assert_eq!(c.require_record().unwrap().backend, Backend::Dir);
    (t, c)
}

fn new(c: &Clove, branch: &str) -> CloneInfo {
    let opts = NewOptions {
        branch: Some(branch.into()),
        ..Default::default()
    };
    c.new_clone(&opts, &Silent).unwrap()
}

fn golden_attached(c: &Clove) -> bool {
    c.store().unwrap().golden_stuck(&c.layout())
}

fn dirty(c: &Clove, name: &str) -> bool {
    !git(&c.clone_worktree(name), &["status", "--porcelain"]).is_empty()
}

#[test]
fn operation_stats_count_only_completed_operations() {
    let (_t, c) = repo();
    new(&c, "a");
    c.mount("a").unwrap();
    let opts = crate::update::UpdateOptions {
        fetch: false,
        ..Default::default()
    };
    c.update("a", &opts, &Silent).unwrap();
    assert!(c.operation_stats().is_empty());

    commit(&c.root, "next", "base change");
    c.update("a", &opts, &Silent).unwrap();
    c.checkpoint("a", None, &Silent).unwrap();
    c.rewind("a", &RewindOptions::default(), &Silent).unwrap();
    let forks = ForkOptions {
        names: vec!["a-b".into(), "a-c".into()],
        ..Default::default()
    };
    c.fork("a", &forks, &Silent).unwrap();
    c.unmount("a", false).unwrap();
    c.unmount("a", false).unwrap();
    c.mount("a").unwrap();
    c.remove_or_defer("a-b", &RemoveOptions::default(), &Silent)
        .unwrap();
    c.restore("a-b", None, &Silent).unwrap();
    assert!(c.restore("a-b", None, &Silent).is_err());
    c.remove("a-b", &RemoveOptions::default(), &Silent).unwrap();
    assert!(c.remove("a-b", &RemoveOptions::default(), &Silent).is_err());
    c.purge_trash(&["a-b".into()]).unwrap();
    c.remove(
        "a-c",
        &RemoveOptions {
            purge: true,
            ..Default::default()
        },
        &Silent,
    )
    .unwrap();

    let stats = c.operation_stats();
    let runs: Vec<_> = stats.iter().map(|s| (s.operation.as_str(), s.runs)).collect();
    assert_eq!(
        runs,
        [
            ("checkpoint", 1),
            ("fork", 1),
            ("mount", 1),
            ("purge", 1),
            ("remove", 3),
            ("restore", 1),
            ("rewind", 1),
            ("unmount", 1),
            ("update", 1)
        ]
    );
    let removed = stats.iter().find(|s| s.operation == "remove").unwrap();
    let methods: Vec<_> = removed.recent.iter().map(|s| s.method.as_deref()).collect();
    assert_eq!(methods, [Some("permanent"), Some("trash"), Some("trash")]);
}

#[test]
fn new_unmount_and_rm() {
    let (_t, c) = repo();
    assert_eq!(c.current_generation().unwrap(), Some(1));
    assert!(!golden_attached(&c));

    let info = new(&c, "feat/x");
    assert_eq!(info.name, "feat-x");
    assert!(info.mounted);
    assert_eq!(info.branch.as_deref(), Some("feat/x"));
    assert_eq!(
        std::fs::read_to_string(info.path.join("README")).unwrap(),
        "one\n"
    );
    assert_eq!(git(&info.path, &["rev-parse", "--abbrev-ref", "HEAD"]), "feat/x");
    assert!(!dirty(&c, "feat-x"));
    assert_eq!(c.resolve("feat/x").unwrap(), "feat-x");
    assert_eq!(c.status().unwrap().mounted, 1);

    c.unmount("feat-x", false).unwrap();
    assert!(!c.info("feat-x", false).unwrap().mounted);
    assert!(!info.path.join("README").exists());

    // Clean: `rm` mounts it to check, then removes it.
    c.remove("feat-x", &RemoveOptions::default(), &Silent).unwrap();
    assert!(c.clone_names().unwrap().is_empty());
    assert!(!c.clone_dir("feat-x").exists());
    assert!(!c.clone_mount("feat-x").exists());
    assert!(!c.clone_admin("feat-x").exists());
    assert_eq!(c.history()[0].name, "feat-x");
    assert!(crate::git::ref_exists(&c.root, "refs/heads/feat/x"));
    assert_eq!(c.gc(false).unwrap(), Vec::<String>::new());
}

#[test]
fn rm_refuses_uncommitted_work_even_unmounted() {
    let (_t, c) = repo();
    let info = new(&c, "wip");
    std::fs::write(info.path.join("notes.txt"), "work").unwrap();
    c.unmount("wip", false).unwrap();

    for err in [
        c.remove("wip", &RemoveOptions::default(), &Silent).unwrap_err(),
        c.remove_or_defer("wip", &RemoveOptions::default(), &Silent)
            .unwrap_err(),
    ] {
        assert!(format!("{err:#}").contains("uncommitted changes"), "{err:#}");
        assert!(
            format!("{err:#}")
                .contains("`clove rm --force wip`: they go to the trash with the clone (restorable for 7d)"),
            "{err:#}"
        );
    }
    let purge = RemoveOptions {
        purge: true,
        ..Default::default()
    };
    let err = c.remove("wip", &purge, &Silent).unwrap_err();
    assert!(
        format!("{err:#}")
            .contains("`clove rm --force --purge wip`: they are deleted with the clone, for good"),
        "{err:#}"
    );
    assert_eq!(
        std::fs::read_to_string(info.path.join("notes.txt")).unwrap(),
        "work"
    );

    let force = RemoveOptions {
        force: true,
        delete_branch: true,
        ..Default::default()
    };
    c.remove("wip", &force, &Silent).unwrap();
    assert!(c.clone_names().unwrap().is_empty());
    // `-d` keeps a branch with commits the base lacks; this one has none.
    assert!(!crate::git::ref_exists(&c.root, "refs/heads/wip"));
}

#[test]
fn refresh_makes_a_new_generation_and_leaves_clones_alone() {
    let (_t, c) = repo();
    let old = new(&c, "old");
    commit(&c.root, "CHANGES", "two\n");

    let meta = c.refresh(&Silent).unwrap();
    assert_eq!(meta.generation, 2);
    assert_eq!(c.current_generation().unwrap(), Some(2));
    assert!(!c.golden_gen_dir(1).exists());
    assert!(!golden_attached(&c));

    let fresh = new(&c, "fresh");
    assert_eq!(fresh.golden_generation, 2);
    assert!(fresh.path.join("CHANGES").is_file());
    assert!(!old.path.join("CHANGES").exists());
    assert!(c.info("old", false).unwrap().mounted);
    assert!(!dirty(&c, "old"));
}

#[test]
fn clones_get_their_own_submodules_not_the_golden_images() {
    let (t, mut c) = repo();
    let lib = t.path().canonicalize().unwrap().join("lib");
    std::fs::create_dir_all(&lib).unwrap();
    git(&lib, &["init", "-q", "-b", "main"]);
    commit(&lib, "LIB", "lib\n");
    git(
        &c.root,
        &[
            "-c",
            "protocol.file.allow=always",
            "submodule",
            "add",
            "-q",
            lib.to_str().unwrap(),
            "vendor/lib",
        ],
    );
    git(&c.root, &["commit", "-qm", "lib"]);
    c.config.steps = vec![step("submodules", |s| {
        s.warm = Some("git -c protocol.file.allow=always submodule update -q --init".into())
    })];
    c.refresh(&Silent).unwrap();

    let a = new(&c, "a");
    let sub = a.path.join("vendor/lib");
    assert!(sub.join(".git").is_dir());
    assert_eq!(Path::new(&git(&sub, &["rev-parse", "--show-toplevel"])), sub);
    assert!(!dirty(&c, "a"));
    assert_eq!(
        Path::new(&git(&sub, &["rev-parse", "--absolute-git-dir"])),
        sub.join(".git")
    );
}

#[test]
fn rewind_restores_files_and_keeps_what_it_replaced() {
    let (_t, c) = repo();
    let info = new(&c, "cp");
    let file = info.path.join("a.txt");
    std::fs::write(&file, "before").unwrap();
    c.checkpoint("cp", Some("one"), &Silent).unwrap();
    std::fs::write(&file, "after").unwrap();
    std::fs::write(info.path.join("b.txt"), "new").unwrap();

    let rewind = |id: &str| {
        let opts = RewindOptions {
            id: Some(id.into()),
            ..Default::default()
        };
        c.rewind("cp", &opts, &Silent).unwrap()
    };
    let r = rewind("one");
    assert_eq!(r.saved.as_deref(), Some("before-rewind"));
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "before");
    assert!(!info.path.join("b.txt").exists());
    assert!(c.info("cp", false).unwrap().mounted);
    let ids: Vec<String> = c
        .checkpoints("cp")
        .unwrap()
        .into_iter()
        .map(|i| i.meta.id)
        .collect();
    assert!(
        ids.contains(&"one".to_string()) && ids.contains(&"before-rewind".to_string()),
        "{ids:?}"
    );

    rewind("before-rewind");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "after");
    assert!(info.path.join("b.txt").exists());
}

#[test]
fn rename_moves_the_clone_and_its_branch() {
    let (_t, c) = repo();
    new(&c, "old-name");
    let renamed = c
        .rename("old-name", "new-name", &RenameOptions::default(), &Silent)
        .unwrap();
    assert!(renamed.branch_renamed);
    assert_eq!(c.clone_names().unwrap(), ["new-name"]);
    assert!(!c.clone_mount("old-name").exists());
    let wt = c.clone_worktree("new-name");
    assert_eq!(renamed.clone.path, wt);
    assert!(wt.join("README").is_file());
    assert_eq!(git(&wt, &["rev-parse", "--abbrev-ref", "HEAD"]), "new-name");
    assert!(!dirty(&c, "new-name"));
    assert_eq!(c.gc(false).unwrap(), Vec::<String>::new());
}

#[test]
fn rename_branch_keeps_the_clone_and_its_folder() {
    let (_t, c) = repo();
    let info = new(&c, "feat/x");
    c.unmount("feat-x", false).unwrap();
    let renamed = c.rename_branch("feat-x", "fix/y", &Silent).unwrap();
    assert!(renamed.branch_renamed);
    assert_eq!(renamed.pushed, None);
    assert_eq!(c.clone_names().unwrap(), ["feat-x"]);
    assert_eq!(renamed.clone.path, info.path);
    assert_eq!(renamed.clone.branch.as_deref(), Some("fix/y"));
    assert!(
        !renamed.clone.mounted,
        "renaming a branch doesn't mount the clone"
    );
    let meta = c.clone_meta("feat-x").unwrap().unwrap();
    assert_eq!(meta.past[0].branch.as_deref(), Some("feat/x"));

    c.mount("feat-x").unwrap();
    let wt = c.clone_worktree("feat-x");
    assert_eq!(git(&wt, &["rev-parse", "--abbrev-ref", "HEAD"]), "fix/y");
    assert!(
        c.rename_branch("feat-x", "fix/y", &Silent).is_err(),
        "already its name"
    );
    assert!(c.rename_branch("feat-x", "main", &Silent).is_err(), "taken");
    assert!(c.rename_branch("feat-x", "bad..name", &Silent).is_err());
}

#[test]
fn fork_copies_uncommitted_work() {
    let (_t, c) = repo();
    let src = new(&c, "src");
    std::fs::write(src.path.join("w.txt"), "draft").unwrap();
    let opts = ForkOptions {
        names: vec!["copy".into()],
        ..Default::default()
    };
    let forks = c.fork("src", &opts, &Silent).unwrap();
    assert_eq!(forks.len(), 1);
    assert_eq!(forks[0].forked_from.as_deref(), Some("src"));
    assert_eq!(
        std::fs::read_to_string(forks[0].path.join("w.txt")).unwrap(),
        "draft"
    );
    // The source is untouched and both stay usable.
    assert!(src.path.join("w.txt").is_file());
    assert!(dirty(&c, "src") && dirty(&c, "copy"));
}

#[test]
fn gc_finishes_what_interrupted_operations_left() {
    let (_t, c) = repo();
    // Clones whose git registration someone deleted: one clean, one not.
    new(&c, "lost");
    let keep = new(&c, "keep");
    std::fs::write(keep.path.join("work.txt"), "mine").unwrap();
    for n in ["lost", "keep"] {
        std::fs::remove_dir_all(c.clone_admin(n)).unwrap();
    }
    // A refresh that died while warming, and a generation it never dropped.
    c.store().unwrap().golden_attach(&c.layout(), 1).unwrap();
    std::fs::create_dir_all(c.golden_gen_dir(7)).unwrap();

    let plan = c.gc(false).unwrap();
    for want in [
        "unmount golden image left mounted by an interrupted refresh",
        "remove old golden gen-7",
        "remove clone lost: unregistered from git outside clove, unless it has uncommitted changes",
    ] {
        assert!(plan.iter().any(|a| a == want), "{want}: {plan:?}");
    }
    assert!(golden_attached(&c), "a dry run changes nothing");

    let done = c.gc(true).unwrap();
    assert!(
        done.iter().any(|a| a.starts_with("kept clone keep: ")),
        "{done:?}"
    );
    assert!(!golden_attached(&c));
    assert!(!c.golden_gen_dir(7).exists());
    assert_eq!(c.clone_names().unwrap(), ["keep"]);
    // Kept, and registered again, so `clove rm` can look at it.
    assert!(c.clone_admin("keep").is_dir());
    assert!(dirty(&c, "keep"));
    // `new` still works from the generation gc put back.
    assert!(new(&c, "after").path.join("README").is_file());
}

#[test]
fn gc_puts_back_a_clone_an_interrupted_rewind_left_aside() {
    let (_t, c) = repo();
    let info = new(&c, "rw");
    std::fs::write(info.path.join("a.txt"), "kept").unwrap();
    c.unmount("rw", false).unwrap();
    // A rewind that died between moving the clone's storage aside and
    // putting the checkpoint's copy in its place.
    let dir = c.clone_dir("rw");
    std::fs::rename(dir.join("tree"), dir.join("tree.rewinding")).unwrap();

    let want = "put back clone rw: a rewind was interrupted".to_string();
    assert!(c.gc(false).unwrap().contains(&want));
    assert!(c.gc(true).unwrap().contains(&want));
    let wt = c.mount("rw").unwrap();
    assert_eq!(std::fs::read_to_string(wt.join("a.txt")).unwrap(), "kept");
    assert_eq!(c.gc(false).unwrap(), Vec::<String>::new());
}

#[test]
fn abort_by_request_removes_a_finished_clone() {
    let (_t, c) = repo();
    let opts = NewOptions {
        branch: Some("req".into()),
        ..Default::default()
    };
    c.new_clone_with_request(&opts, Some("req-1"), &Silent).unwrap();
    c.abort_clone_by_request("req-1", By::OpencodeHook, &Silent)
        .unwrap();
    assert!(c.clone_names().unwrap().is_empty());
    assert!(!c.clone_dir("req").exists());
    assert!(!c.clone_admin("req").exists());
}

#[test]
fn deinit_only_without_clones() {
    let (_t, c) = repo();
    new(&c, "x");
    let err = c.deinit(&Silent).unwrap_err();
    assert!(format!("{err:#}").contains("remove the clones first"), "{err:#}");
    c.remove("x", &RemoveOptions::default(), &Silent).unwrap();
    let err = c.deinit(&Silent).unwrap_err();
    assert!(format!("{err:#}").contains("the trash holds 1"), "{err:#}");
    assert_eq!(c.empty_trash(None).unwrap().len(), 1);
    c.deinit(&Silent).unwrap();
    assert!(!c.state.exists());
    assert!(!c.config.clone_root.exists());
}

#[test]
fn deinit_all_removes_clones_and_trash() {
    let (_t, c) = repo();
    new(&c, "x");
    new(&c, "y");
    c.fork(
        "y",
        &ForkOptions {
            names: vec!["y-a".into()],
            ..Default::default()
        },
        &Silent,
    )
    .unwrap();
    new(&c, "gone");
    c.remove("gone", &RemoveOptions::default(), &Silent).unwrap();
    c.unmount("x", false).unwrap();
    let plan = c.deinit_plan().unwrap();
    let names: Vec<&str> = plan.clones.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names.len(), 3);
    let pos = |n: &str| names.iter().position(|x| *x == n).unwrap();
    assert!(pos("y-a") < pos("y"), "forks first: {names:?}");
    assert_eq!(plan.trash, 1);
    assert!(plan.needs_force().is_empty(), "{plan:?}");

    let done = c.deinit_all(false, &Silent).unwrap();
    assert_eq!(done.removed.len(), 3);
    assert_eq!(done.trash_emptied, 1);
    assert!(!c.state.exists());
    assert!(!c.config.clone_root.exists());
    assert!(!c.clone_admin("x").exists());
    // The branches stay in the repo.
    git(&c.root, &["rev-parse", "--verify", "refs/heads/x"]);
}

#[test]
fn deinit_all_refuses_work_unless_forced() {
    let (_t, c) = repo();
    new(&c, "edits");
    std::fs::write(c.clone_worktree("edits").join("new.txt"), "wip\n").unwrap();
    new(&c, "ahead");
    commit(&c.clone_worktree("ahead"), "more", "two\n");
    new(&c, "clean");

    let plan = c.deinit_plan().unwrap();
    let risky: Vec<(&str, Option<String>)> = plan
        .needs_force()
        .iter()
        .map(|c| (c.name.as_str(), c.risk()))
        .collect();
    assert_eq!(risky.len(), 2, "{risky:?}");
    let edits = plan.clones.iter().find(|c| c.name == "edits").unwrap();
    assert_eq!((edits.dirty, edits.unpushed), (Some(true), Some(0)));
    let ahead = plan.clones.iter().find(|c| c.name == "ahead").unwrap();
    assert_eq!((ahead.dirty, ahead.unpushed), (Some(false), Some(1)));

    let err = format!("{:#}", c.deinit_all(false, &Silent).unwrap_err());
    assert!(err.contains("edits: uncommitted changes"), "{err}");
    assert!(err.contains("ahead: 1 unpushed commit"), "{err}");
    assert_eq!(c.clone_names().unwrap().len(), 3, "nothing removed");

    let done = c.deinit_all(true, &Silent).unwrap();
    assert_eq!(done.removed.len(), 3);
    assert!(!c.state.exists());
    let tip = git(&c.root, &["log", "-1", "--format=%s", "refs/heads/ahead"]);
    assert_eq!(tip, "more", "commits stay on their branch");
}

fn step(name: &str, f: impl FnOnce(&mut crate::Step)) -> crate::Step {
    let mut s = crate::Step {
        name: name.into(),
        wrap: false,
        ..Default::default()
    };
    f(&mut s);
    s
}

fn lines(p: &Path) -> Vec<String> {
    std::fs::read_to_string(p)
        .unwrap_or_default()
        .lines()
        .map(str::to_string)
        .collect()
}

#[test]
fn clones_get_their_identity_and_the_lowest_free_port_slot() {
    let (t, mut c) = repo();
    let log = t.path().join("env.log");
    let print = format!(
        "echo \"$CLOVE_CLONE|$CLOVE_REPO|$CLOVE_BRANCH|$CLOVE_PORT_OFFSET|$CLOVE_PATH|${{#CLOVE_ID}}\" >> {}",
        log.display()
    );
    c.config.exec = crate::Exec::None;
    c.config.steps = vec![step("print", |s| {
        s.warm = Some(print.clone());
        s.setup = Some(print.clone());
    })];
    c.refresh(&Silent).unwrap();
    assert_eq!(
        lines(&log),
        [format!("|app|||{}|0", c.golden_worktree().display())],
        "warm steps get no clone's identity"
    );
    std::fs::remove_file(&log).unwrap();

    for b in ["feat/a", "feat/b", "feat/c"] {
        new(&c, b);
    }
    let wt = |n: &str| c.clone_worktree(n).display().to_string();
    assert_eq!(
        lines(&log),
        [
            format!("feat-a|app|feat/a|10|{}|8", wt("feat-a")),
            format!("feat-b|app|feat/b|20|{}|8", wt("feat-b")),
            format!("feat-c|app|feat/c|30|{}|8", wt("feat-c")),
        ]
    );
    assert_eq!(c.info("feat-b", false).unwrap().port_offset, Some(20));

    c.remove("feat-b", &RemoveOptions::default(), &Silent).unwrap();
    assert_eq!(
        new(&c, "feat/d").port_offset,
        Some(20),
        "the freed slot is reused"
    );
    assert_eq!(c.port_slot("feat-a").unwrap(), 1, "a slot stays with its clone");

    let id = c.identity("feat-d").unwrap();
    assert_eq!(
        (id.slot, id.port_offset, id.branch.as_deref()),
        (2, 20, Some("feat/d"))
    );
    let env = std::fs::read_to_string(c.clone_mount("feat-d").join(".clove-env")).unwrap();
    assert!(
        env.contains("CLOVE_CLONE=feat-d\n") && env.contains("CLOVE_PORT_OFFSET=20\n"),
        "{env}"
    );
    assert!(
        !env.contains("CLOVE_BRANCH"),
        "a loaded shell would keep a stale branch: {env}"
    );
}

#[test]
fn the_clone_id_survives_renames_the_trash_and_restore_as() {
    let (_t, c) = repo();
    let first = new(&c, "feat/x").id.expect("made at creation");
    assert!(
        first.len() == 8 && first.bytes().all(|b| b.is_ascii_hexdigit()),
        "{first}"
    );
    let other = new(&c, "feat/y").id.unwrap();
    assert_ne!(first, other);

    c.rename("feat-x", "renamed", &RenameOptions::default(), &Silent)
        .unwrap();
    assert_eq!(c.clone_id("renamed").unwrap(), first);
    let env = std::fs::read_to_string(c.clone_mount("renamed").join(".clove-env")).unwrap();
    assert!(env.contains(&format!("CLOVE_ID={first}\n")), "{env}");

    force_rm(&c, "renamed");
    assert_eq!(
        c.restore("renamed", None, &Silent).unwrap().clone.id,
        Some(first.clone())
    );

    force_rm(&c, "renamed");
    let back = c.restore("renamed", Some("again"), &Silent).unwrap();
    assert_eq!(back.clone.id, Some(first.clone()));
    assert_eq!(c.identity("again").unwrap().id, first);
    assert_eq!(c.clone_id("feat-y").unwrap(), other);
}

#[test]
fn clones_without_an_id_get_one_on_next_use() {
    let (_t, c) = repo();
    new(&c, "feat/x");
    std::fs::remove_file(c.clone_dir("feat-x").join("id")).unwrap();
    assert_eq!(c.info("feat-x", false).unwrap().id, None);
    let id = c.clone_env(&c.clone_worktree("feat-x"), "feat-x")["CLOVE_ID"].clone();
    assert_eq!(c.info("feat-x", false).unwrap().id, Some(id.clone()));
    assert_eq!(c.clone_id("feat-x").unwrap(), id);
}

#[test]
fn teardown_runs_last_step_first_and_a_failure_warns_unless_strict() {
    let (t, mut c) = repo();
    let log = t.path().join("teardown.log");
    let say = |w: &str| {
        format!(
            "echo \"{w} $CLOVE_CLONE $(basename \"$PWD\")\" >> {}",
            log.display()
        )
    };
    c.config.exec = crate::Exec::None;
    c.config.steps = vec![
        step("db", |s| s.teardown = Some(say("db"))),
        step("web", |s| s.teardown = Some(format!("{}; exit 3", say("web")))),
    ];
    new(&c, "one");
    let warnings = std::sync::Mutex::new(vec![]);
    let r = |e: crate::Event| {
        if let crate::Event::Warn { message } = e {
            warnings.lock().unwrap().push(message);
        }
    };
    c.remove("one", &RemoveOptions::default(), &r).unwrap();
    assert_eq!(lines(&log), ["web one app", "db one app"]);
    assert!(
        c.clone_meta("one").unwrap().is_none(),
        "a failed teardown doesn't stop the removal"
    );
    let w = warnings.into_inner().unwrap();
    assert!(w.len() == 1 && w[0].contains("teardown web failed"), "{w:?}");

    std::fs::remove_file(&log).unwrap();
    new(&c, "two");
    let strict = RemoveOptions {
        teardown: crate::Teardown::Strict,
        ..Default::default()
    };
    let err = c.remove_or_defer("two", &strict, &Silent).unwrap_err();
    assert!(format!("{err:#}").contains("`two` is kept"), "{err:#}");
    assert!(c.info("two", false).unwrap().mounted, "nothing was removed");

    std::fs::remove_file(&log).unwrap();
    let skip = RemoveOptions {
        teardown: crate::Teardown::Skip,
        ..Default::default()
    };
    c.remove_or_defer("two", &skip, &Silent).unwrap();
    assert!(!log.exists());
    assert!(c.clone_meta("two").unwrap().is_none());
}

fn force_rm(c: &Clove, name: &str) {
    let opts = RemoveOptions {
        force: true,
        delete_branch: true,
        ..Default::default()
    };
    c.remove(name, &opts, &Silent).unwrap();
}

/// Uncommitted, staged and ignored work in a clone, as `restore` must bring it back.
fn some_work(c: &Clove, wt: &Path) {
    std::fs::write(c.common_dir.join("info/exclude"), "*.log\n").unwrap();
    std::fs::write(wt.join("notes.txt"), "draft").unwrap();
    std::fs::write(wt.join("debug.log"), "ignored").unwrap();
    std::fs::write(wt.join("staged.txt"), "staged").unwrap();
    git(wt, &["add", "staged.txt"]);
}

fn assert_work(wt: &Path) {
    assert_eq!(std::fs::read_to_string(wt.join("notes.txt")).unwrap(), "draft");
    assert_eq!(std::fs::read_to_string(wt.join("debug.log")).unwrap(), "ignored");
    assert_eq!(git(wt, &["diff", "--cached", "--name-only"]), "staged.txt");
    assert_eq!(git(wt, &["status", "--porcelain"]), "A  staged.txt\n?? notes.txt");
}

#[test]
fn trash_and_status_never_measure_trash_sizes() {
    let (_t, c) = repo();
    let measured = || crate::sizes::MEASURED.with(std::cell::Cell::get);
    new(&c, "feat/x");
    force_rm(&c, "feat-x");
    assert_eq!(c.trash()[0].bytes, None);
    assert_eq!(c.trash_summary().bytes, 0);
    assert_eq!(c.status().unwrap().trash.entries, 1);
    assert!(c.trash_due().is_empty());
    assert_eq!(measured(), 0);

    assert_eq!(c.measure_due().unwrap(), 1);
    let bytes = c.trash()[0].bytes.unwrap();
    assert!(bytes > 0);
    assert_eq!(c.measure_due().unwrap(), 0, "fresh: nothing to measure");
    // Measuring again would see this; until the entry is due nobody does.
    let id = c.trash_entries()[0].id.clone();
    std::fs::write(c.layout().trash_entry(&id).join("extra"), vec![0u8; 1 << 20]).unwrap();
    assert_eq!(c.trash()[0].bytes, Some(bytes));
    assert_eq!(c.trash_summary().bytes, bytes);
    assert_eq!(c.status().unwrap().trash.bytes, bytes);
    assert_eq!(measured(), 1);
}

#[test]
fn a_trashed_clone_keeps_the_size_it_had_live() {
    let (_t, c) = repo();
    let measured = || crate::sizes::MEASURED.with(std::cell::Cell::get);
    new(&c, "feat/x");
    let at = crate::util::now_unix();
    let size = format!(r#"{{"own":12345,"at":{at}}}"#);
    std::fs::write(c.clone_dir("feat-x").join("size.json"), &size).unwrap();
    force_rm(&c, "feat-x");
    assert_eq!(c.trash()[0].bytes, Some(12345));
    assert_eq!(c.measure_due().unwrap(), 0);
    assert_eq!(measured(), 0);

    // With checkpoints the live size leaves theirs out: measured instead.
    new(&c, "feat/y");
    std::fs::write(c.clone_dir("feat-y").join("size.json"), &size).unwrap();
    c.checkpoint("feat-y", None, &Silent).unwrap();
    force_rm(&c, "feat-y");
    let y = c.trash().into_iter().find(|i| i.entry.name == "feat-y").unwrap();
    assert_eq!(y.bytes, None);
}

#[test]
fn rm_goes_to_the_trash_and_restore_brings_it_back_as_it_was() {
    let (_t, c) = repo();
    let info = new(&c, "feat/x");
    let head = git(&info.path, &["rev-parse", "HEAD"]);
    some_work(&c, &info.path);
    let slot = c.port_slot("feat-x").unwrap();
    force_rm(&c, "feat-x");

    assert!(c.clone_names().unwrap().is_empty());
    assert!(!c.clone_admin("feat-x").exists());
    assert!(!git(&c.root, &["worktree", "list"]).contains("feat-x"));
    assert!(
        !crate::git::ref_exists(&c.root, "refs/heads/feat/x"),
        "the branch went, as rm does"
    );
    let trash = c.trash();
    assert_eq!(trash.len(), 1);
    let id = trash[0].entry.id.clone();
    assert_eq!(
        (trash[0].entry.name.as_str(), trash[0].entry.by),
        ("feat-x", By::Hand)
    );
    assert!(trash[0].entry.branch_deleted);
    assert_eq!(c.history()[0].trash.as_deref(), Some(id.as_str()));
    let gone = format!("{:#}", c.info("feat-x", false).unwrap_err());
    assert!(gone.contains("clove restore feat-x"), "{gone}");

    let back = c.restore("feat-x", None, &Silent).unwrap();
    assert!(back.branch_created);
    assert_eq!(back.note, None);
    assert_eq!(back.clone.path, info.path);
    assert_work(&info.path);
    assert_eq!(git(&info.path, &["rev-parse", "--abbrev-ref", "HEAD"]), "feat/x");
    assert_eq!(git(&info.path, &["rev-parse", "HEAD"]), head);
    assert!(git(&c.root, &["worktree", "list"]).contains("feat-x"));
    assert_eq!(c.port_slot("feat-x").unwrap(), slot);
    assert!(c.trash().is_empty());
    assert!(!crate::git::ref_exists(
        &c.root,
        &format!("refs/clove/trash/{id}")
    ));
    assert_eq!(c.gc(false).unwrap(), Vec::<String>::new());
}

#[test]
fn restore_refuses_a_taken_name_and_comes_back_under_another() {
    let (_t, c) = repo();
    let info = new(&c, "x");
    some_work(&c, &info.path);
    let opts = RemoveOptions {
        force: true,
        ..Default::default()
    };
    c.remove("x", &opts, &Silent).unwrap();
    let again = new(&c, "x");
    assert_eq!(c.port_slot("x").unwrap(), 1);

    let err = format!("{:#}", c.restore("x", None, &Silent).unwrap_err());
    assert!(
        err.contains("--as <new-name>") && err.contains("a clone named `x` exists"),
        "{err}"
    );
    assert_eq!(c.trash().len(), 1, "a refused restore leaves the entry");

    let back = c.restore("x", Some("x-old"), &Silent).unwrap();
    let wt = c.clone_worktree("x-old");
    assert_eq!(back.clone.name, "x-old");
    assert_work(&wt);
    assert!(
        back.note.as_deref().unwrap_or_default().contains("detached"),
        "{back:?}"
    );
    assert_eq!(git(&wt, &["rev-parse", "--abbrev-ref", "HEAD"]), "HEAD");
    assert_eq!(
        c.port_slot("x-old").unwrap(),
        2,
        "its old slot is taken by the new x"
    );
    assert!(!dirty(&c, "x") && again.path.join("README").is_file());
    assert_eq!(c.clone_meta("x-old").unwrap().unwrap().past[0].name, "x");
}

#[test]
fn purge_and_keep_zero_skip_the_trash_and_old_entries_expire() {
    let (_t, mut c) = repo();
    new(&c, "a");
    let purge = RemoveOptions {
        purge: true,
        ..Default::default()
    };
    c.remove("a", &purge, &Silent).unwrap();
    assert!(c.trash().is_empty());
    assert_eq!(c.history()[0].trash, None);

    new(&c, "b");
    c.remove("b", &RemoveOptions::default(), &Silent).unwrap();
    let id = c.trash()[0].entry.id.clone();
    assert!(c.trash_due().is_empty());
    let entry = c.layout().trash_entry(&id).join("entry.json");
    let mut e: crate::TrashEntry = crate::repo::read_json(&entry).unwrap().unwrap();
    e.at -= 8 * 86_400;
    crate::repo::write_json(&entry, &e).unwrap();
    let due = c.trash_due();
    assert_eq!(due.len(), 1);
    assert_eq!(due[0].why, crate::PurgeWhy::Expired);
    let before = c.operation_stats();
    let listed = c.gc(false).unwrap();
    assert_eq!(c.operation_stats(), before);
    assert!(
        listed.iter().any(|a| a.starts_with("delete b from the trash")),
        "{listed:?}"
    );
    c.gc(true).unwrap();
    assert!(c.trash().is_empty());
    assert!(!c.layout().trash_entry(&id).exists());

    c.config.trash.keep_secs = 0;
    new(&c, "d");
    c.remove("d", &RemoveOptions::default(), &Silent).unwrap();
    assert!(c.trash().is_empty());
    assert!(!c.layout().trash_entry("d").exists());
}

#[test]
fn gc_puts_back_what_an_interrupted_trash_or_restore_left() {
    let (_t, c) = repo();
    let info = new(&c, "x");
    some_work(&c, &info.path);
    let opts = RemoveOptions {
        force: true,
        ..Default::default()
    };
    c.remove("x", &opts, &Silent).unwrap();
    let id = c.trash()[0].entry.id.clone();
    let dir = c.layout().trash_entry(&id);

    // A restore killed after it moved the git registration back.
    let mut e: crate::TrashEntry = crate::repo::read_json(&dir.join("entry.json")).unwrap().unwrap();
    e.restoring = Some("x".into());
    crate::repo::write_json(&dir.join("entry.json"), &e).unwrap();
    std::fs::rename(c.common_dir.join("clove-trash").join(&id), c.clone_admin("x")).unwrap();
    assert!(c.trash().is_empty(), "an entry mid-restore is not listed");
    let actions = c.gc(true).unwrap();
    assert!(actions[0].contains("restore was interrupted"), "{actions:?}");
    assert!(!c.clone_admin("x").exists());
    assert_eq!(c.trash().len(), 1);

    // A move to the trash killed before the state folder moved.
    std::fs::rename(dir.join("clone"), c.clone_dir("x")).unwrap();
    let actions = c.gc(true).unwrap();
    assert!(actions[0].contains("put back clone x"), "{actions:?}");
    assert!(!dir.exists());
    assert!(c.clone_admin("x").exists());
    c.mount("x").unwrap();
    assert_work(&info.path);
}

#[test]
fn gc_drops_a_trash_entry_that_holds_nothing() {
    let (_t, c) = repo();
    new(&c, "x");
    force_rm(&c, "x");
    let id = c.trash()[0].entry.id.clone();
    let mut e: crate::TrashEntry = crate::repo::read_json(&c.layout().trash_entry(&id).join("entry.json"))
        .unwrap()
        .unwrap();
    e.id = format!("{id}-2");
    let empty = c.layout().trash_entry(&e.id);
    std::fs::create_dir_all(&empty).unwrap();
    crate::repo::write_json(&empty.join("entry.json"), &e).unwrap();

    let want = vec![format!("remove empty trash entry {}", e.id)];
    assert_eq!(c.gc(false).unwrap(), want);
    assert_eq!(c.gc(true).unwrap(), want);
    assert!(!empty.exists());
    assert_eq!(c.trash().len(), 1, "the real entry stays");
    assert_eq!(c.gc(false).unwrap(), Vec::<String>::new());
}

#[test]
fn removals_racing_on_one_clone_trash_it_once() {
    let (_t, c) = repo();
    new(&c, "x");
    let opts = RemoveOptions {
        force: true,
        ..Default::default()
    };
    std::thread::scope(|s| {
        for _ in 0..4 {
            s.spawn(|| {
                let _ = c.remove("x", &opts, &Silent);
            });
        }
    });
    assert_eq!(c.trash().len(), 1);
    assert_eq!(c.history().len(), 1);
    assert_eq!(c.gc(false).unwrap(), Vec::<String>::new());
}

#[test]
fn checkpoints_go_to_the_trash_and_come_back_with_the_clone() {
    let (_t, c) = repo();
    let info = new(&c, "cp");
    let file = info.path.join("a.txt");
    std::fs::write(&file, "before").unwrap();
    c.checkpoint("cp", Some("one"), &Silent).unwrap();
    std::fs::write(&file, "after").unwrap();
    let ids = |name: &str| -> Vec<(String, String)> {
        c.checkpoints(name)
            .unwrap()
            .into_iter()
            .map(|i| (i.meta.id, i.meta.clone))
            .collect()
    };
    let rewind = |name: &str| {
        let opts = RewindOptions {
            id: Some("one".into()),
            no_save: true,
            ..Default::default()
        };
        c.rewind(name, &opts, &Silent).unwrap();
    };
    let has_ref = |r: &str| crate::git::ref_exists(&c.root, r);

    force_rm(&c, "cp");
    let id = c.trash()[0].entry.id.clone();
    assert_eq!(c.trash()[0].checkpoints, 1);
    assert!(!has_ref("refs/clove/checkpoints/cp/one"));
    assert!(has_ref(&format!("refs/clove/trash-checkpoints/{id}/one")));
    c.restore("cp", None, &Silent).unwrap();
    assert_eq!(ids("cp"), [("one".to_string(), "cp".to_string())]);
    assert!(has_ref("refs/clove/checkpoints/cp/one"));
    rewind("cp");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "before");

    force_rm(&c, "cp");
    new(&c, "cp");
    let back = c.restore("cp", Some("cp-old"), &Silent).unwrap();
    assert_eq!(ids("cp-old"), [("one".to_string(), "cp-old".to_string())]);
    assert!(ids("cp").is_empty(), "the new cp has none of them");
    assert!(has_ref("refs/clove/checkpoints/cp-old/one"));
    std::fs::write(back.clone.path.join("a.txt"), "later").unwrap();
    rewind("cp-old");
    assert_eq!(
        std::fs::read_to_string(back.clone.path.join("a.txt")).unwrap(),
        "before"
    );

    force_rm(&c, "cp-old");
    let id = c.trash()[0].entry.id.clone();
    c.empty_trash(None).unwrap();
    assert!(!has_ref(&format!("refs/clove/trash-checkpoints/{id}/one")));
    assert!(!has_ref("refs/clove/checkpoints/cp-old/one"));
    assert_eq!(c.gc(false).unwrap(), Vec::<String>::new());
}

#[test]
fn a_refresh_records_its_steps_and_log() {
    use crate::RefreshStepState as S;
    let (_t, mut c) = repo();
    c.config.steps = vec![
        step("deps", |s| {
            s.warm = Some("echo installing; touch deps".into());
            s.watch = vec!["lock.txt".into()];
        }),
        step("gen", |s| s.warm = Some("touch gen".into())),
    ];
    commit(&c.root, "lock.txt", "v1\n");
    c.refresh(&Silent).unwrap();
    commit(&c.root, "other", "x\n");
    let meta = c.refresh(&Silent).unwrap();

    let last = c.last_refresh().unwrap();
    assert_eq!(last.outcome, Some(crate::RefreshOutcome::Done));
    assert_eq!(last.pid, std::process::id());
    let names: Vec<_> = last.steps.iter().map(|s| (s.name.as_str(), s.state)).collect();
    assert_eq!(
        names,
        [
            ("clone golden", S::Done),
            ("mount", S::Done),
            ("checkout", S::Done),
            ("warm deps", S::Unchanged),
            ("warm gen", S::Done),
            ("index", S::Done),
            ("unmount", S::Done),
        ]
    );
    assert_eq!(last.steps[3].since_gen, Some(meta.generation - 1));
    assert!(
        last.steps
            .iter()
            .filter(|s| s.state == S::Done)
            .all(|s| s.ms.is_some())
    );
    let log = c.refresh_log(100);
    assert!(
        log[0].contains(&format!("(pid {})", std::process::id())),
        "{log:?}"
    );
    assert!(
        log.iter()
            .any(|l| l.starts_with("  · warm deps") && l.ends_with("unchanged since gen 2"))
    );
    assert!(
        log.last()
            .unwrap()
            .starts_with(&format!("● golden gen {}", meta.generation))
    );

    c.config.steps[1].warm = Some("echo nope; false".into());
    assert!(c.refresh(&Silent).is_err());
    let last = c.last_refresh().unwrap();
    assert_eq!(last.outcome, Some(crate::RefreshOutcome::Failed));
    let failed = last.steps.iter().find(|s| s.name == "warm gen").unwrap();
    assert_eq!(failed.state, S::Failed);
    assert!(last.error.unwrap().contains("warm gen failed"));
    assert!(c.refresh_log(200).iter().any(|l| l == "    │ nope"));
}

#[test]
fn a_detected_nested_warm_that_fails_leaves_the_image_built_without_it() {
    use crate::config::StepOrigin;
    let (_t, mut c) = repo();
    commit(&c.root, "ok", "");
    let nested = step("pnpm-web", |s| {
        s.warm = Some("cd web && pnpm install --frozen-lockfile".into());
        s.watch = vec!["web/pnpm-lock.yaml".into()];
    });
    let root = step("root", |s| s.warm = Some("touch warmed".into()));
    c.config.steps = vec![nested.clone(), root];
    c.config.step_origins = vec![StepOrigin::Detected, StepOrigin::Detected];

    let meta = c.refresh(&Silent).unwrap();
    assert_eq!(meta.failed_steps, ["pnpm-web"]);
    assert_eq!(c.golden_meta().unwrap().unwrap().failed_steps, ["pnpm-web"]);
    assert!(
        new(&c, "after").path.join("warmed").is_file(),
        "later steps still ran"
    );

    // Unchanged inputs skip a step, but not one that failed: it gets another go.
    let again = c.refresh(&Silent).unwrap();
    assert_eq!(again.failed_steps, ["pnpm-web"]);

    for origin in [StepOrigin::Configured, StepOrigin::Overrides] {
        c.config.step_origins[0] = origin;
        assert!(c.refresh(&Silent).is_err(), "{origin:?} fails the refresh");
    }
    c.config.step_origins[0] = StepOrigin::Detected;
    c.config.steps[0].warm = Some("false".into());
    assert!(c.refresh(&Silent).is_err(), "the root install fails the refresh");
}

#[test]
fn a_cancelled_refresh_leaves_the_image_and_the_next_refresh_works() {
    let (t, mut c) = repo();
    let before = new(&c, "before");
    commit(&c.root, "CHANGES", "two\n");
    // A warm step whose child outlives a plain kill of the shell.
    let child = t.path().join("child.pid");
    c.config.steps = vec![step("slow", |s| {
        s.warm = Some(format!("sleep 60 & echo $! > {}; wait", child.display()));
    })];

    let err = std::thread::scope(|s| {
        let waiter = s.spawn(|| {
            for _ in 0..200 {
                if c.refresh_progress().and_then(|p| p.step).as_deref() == Some("warm slow") && child.exists()
                {
                    let p = c.refresh_progress().unwrap();
                    let state = |n: &str| p.steps.iter().find(|s| s.name == n).map(|s| s.state);
                    assert_eq!(state("clone golden"), Some(crate::RefreshStepState::Done));
                    assert_eq!(state("warm slow"), Some(crate::RefreshStepState::Running));
                    assert_eq!(state("index"), Some(crate::RefreshStepState::Pending));
                    assert_eq!(p.position(), Some((4, 6)), "{:?}", p.steps);
                    let asked = c.cancel_refresh().unwrap().unwrap();
                    assert_eq!(asked.pid, std::process::id());
                    assert!(asked.cancelling);
                    return;
                }
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            panic!("the refresh never reached its warm step");
        });
        let err = c.refresh(&Silent).unwrap_err();
        waiter.join().unwrap();
        err
    });
    assert_eq!(
        format!("{err:#}"),
        "refresh cancelled: the golden image stays at gen 1"
    );
    assert!(matches!(
        crate::Refusal::of(&err),
        Some(crate::Refusal::Cancelled { .. })
    ));
    let pid: i32 = std::fs::read_to_string(&child).unwrap().trim().parse().unwrap();
    // SAFETY: signal 0 only checks that the pid exists.
    assert_ne!(unsafe { libc::kill(pid, 0) }, 0, "the step's child was stopped");

    // Nothing left behind: same generation, no half-built one, unlocked.
    assert_eq!(c.current_generation().unwrap(), Some(1));
    assert!(!c.golden_gen_dir(2).exists());
    assert!(!golden_attached(&c));
    assert!(c.refresh_progress().is_none());
    let last = c.last_refresh().unwrap();
    assert_eq!(last.outcome, Some(crate::RefreshOutcome::Cancelled));
    let slow = last.steps.iter().find(|s| s.name == "warm slow").unwrap();
    assert_eq!(slow.state, crate::RefreshStepState::Cancelled);
    assert_eq!(
        c.refresh_log(1),
        ["■ refresh cancelled: the golden image stays at gen 1"]
    );
    assert!(!c.state.join("refresh.cancel").exists());
    assert_eq!(c.gc(false).unwrap(), Vec::<String>::new());
    assert!(new(&c, "during").path.join("README").is_file());
    assert!(c.info("before", false).unwrap().mounted);
    // Auto refresh holds off at this base commit.
    assert!(c.refresh_cancelled().is_some());
    assert!(c.freshness().unwrap().unwrap().cancelled_at.is_some());

    c.config.steps = vec![step("slow", |s| s.warm = Some("true".into()))];
    let meta = c.refresh(&Silent).unwrap();
    assert_eq!(meta.generation, 2);
    assert!(
        c.refresh_cancelled().is_none(),
        "a refresh that finishes clears it"
    );
    assert!(new(&c, "after").path.join("CHANGES").is_file());
    assert!(!before.path.join("CHANGES").exists());
}

#[test]
fn a_refresh_started_during_another_follows_it() {
    let (_t, mut c) = repo();
    commit(&c.root, "CHANGES", "two\n");
    c.config.steps = vec![step("slow", |s| s.warm = Some("sleep 1".into()))];
    let at_warm = |c: &Clove| {
        for _ in 0..200 {
            if c.refresh_progress().and_then(|p| p.step).as_deref() == Some("warm slow") {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
        panic!("the refresh never reached its warm step");
    };
    let seen = std::sync::Mutex::new(vec![]);
    let r = |e: crate::Event| seen.lock().unwrap().push(e);

    // It waits, then finds the image the other one built fresh.
    let (first, second) = std::thread::scope(|s| {
        let first = s.spawn(|| c.refresh(&Silent));
        at_warm(&c);
        let second = c.refresh(&r);
        (first.join().unwrap().unwrap(), second.unwrap())
    });
    assert_eq!((first.generation, second.generation), (2, 2));
    assert_eq!(second.timings[0].step, crate::WAIT_STEP);
    let events = seen.lock().unwrap().clone();
    let said = |pre: &str| {
        events
            .iter()
            .any(|e| matches!(e, crate::Event::Info { message } if message.starts_with(pre)))
    };
    assert!(said(crate::REFRESH_WAIT), "{events:?}");
    assert!(
        said("the other refresh built gen 2, which is fresh"),
        "{events:?}"
    );

    // Cancelling the one it follows stops it too.
    commit(&c.root, "MORE", "three\n");
    c.config.steps = vec![step("slow", |s| s.warm = Some("sleep 5".into()))];
    let err = std::thread::scope(|s| {
        let first = s.spawn(|| c.refresh(&Silent));
        at_warm(&c);
        let second = s.spawn(|| c.refresh(&Silent));
        // Time for the second to start waiting.
        std::thread::sleep(std::time::Duration::from_millis(300));
        c.cancel_refresh().unwrap();
        assert!(first.join().unwrap().is_err());
        second.join().unwrap().unwrap_err()
    });
    assert_eq!(
        format!("{err:#}"),
        "the refresh this one was waiting for was cancelled"
    );
    assert_eq!(c.current_generation().unwrap(), Some(2));
}

#[test]
fn flat_worktrees_follow_the_clone_name_and_keep_their_layout() {
    let (_t, mut c) = repo();
    new(&c, "original");
    c.config.flat_worktree = true;
    c.rename("original", "old", &RenameOptions::default(), &Silent)
        .unwrap();
    assert_eq!(c.worktree_of("old"), c.clone_mount("old").join("app"));
    let flat = new(&c, "feat/x");
    assert_eq!(flat.path, c.clone_mount("feat-x"));
    assert!(!flat.placed);
    assert_eq!(git(&flat.path, &["status", "--porcelain"]), "");

    let fork = c
        .fork(
            "old",
            &ForkOptions {
                names: vec!["copy".into()],
                ..Default::default()
            },
            &Silent,
        )
        .unwrap();
    assert_eq!(fork[0].path, c.clone_mount("copy"));
    assert!(fork[0].path.join("README").is_file());

    c.config.flat_worktree = false;
    c.rename("feat-x", "renamed", &RenameOptions::default(), &Silent)
        .unwrap();
    assert_eq!(c.worktree_of("renamed"), c.clone_mount("renamed"));
    c.remove("renamed", &RemoveOptions::default(), &Silent).unwrap();
    let back = c.restore("renamed", Some("back"), &Silent).unwrap().clone;
    assert_eq!(back.path, c.clone_mount("back"));
    assert_eq!(git(&back.path, &["status", "--porcelain"]), "");
}

#[test]
fn new_with_a_path_puts_the_worktree_there() {
    let (t, c) = repo();
    let tmp = t.path().canonicalize().unwrap();
    // As a tool hands it over: an empty folder it made, through a symlink.
    let at = tmp.join("threads/t-1");
    std::fs::create_dir_all(&at).unwrap();
    std::os::unix::fs::symlink(tmp.join("threads"), tmp.join("link")).unwrap();
    let opts = NewOptions {
        branch: Some("t3/one".into()),
        base: Some(String::new()),
        path: Some(tmp.join("link/t-1")),
        ..Default::default()
    };
    let i = c.new_clone(&opts, &Silent).unwrap();
    assert_eq!((i.path.as_path(), i.placed), (at.as_path(), true));
    let admin = c.clone_admin("t3-one");
    assert_eq!(
        std::fs::read_to_string(at.join(".git")).unwrap(),
        format!("gitdir: {}\n", admin.display())
    );
    assert_eq!(
        std::fs::read_to_string(admin.join("gitdir")).unwrap().trim(),
        at.join(".git").to_string_lossy()
    );
    assert_eq!(git(&at, &["branch", "--show-current"]), "t3/one");
    assert_eq!(git(&at, &["status", "--porcelain", "--ignored=no"]), "");
    assert!(at.join(".clove-env").is_file() && at.join("README").is_file());
    assert_eq!(c.resolve(at.to_str().unwrap()).unwrap(), "t3-one");

    // Again: the same clone, mounted again if it had to be.
    c.unmount("t3-one", false).unwrap();
    assert_eq!(c.new_clone(&opts, &Silent).unwrap().name, "t3-one");
    assert!(at.join("README").is_file());
    let other = NewOptions {
        branch: Some("t3/two".into()),
        name: Some("t3-one".into()),
        ..opts.clone()
    };
    let err = c.new_clone(&other, &Silent).unwrap_err().to_string();
    assert!(err.contains("is on t3/one, not t3/two"), "{err}");
    std::fs::create_dir_all(tmp.join("full")).unwrap();
    std::fs::write(tmp.join("full/x"), "").unwrap();
    let full = NewOptions {
        branch: Some("t3/three".into()),
        path: Some(tmp.join("full")),
        ..Default::default()
    };
    assert!(
        c.new_clone(&full, &Silent)
            .unwrap_err()
            .to_string()
            .contains("not empty")
    );

    // Renamed, it stays where the tool put it.
    c.rename("t3-one", "renamed", &RenameOptions::default(), &Silent)
        .unwrap();
    let r = c.info("renamed", false).unwrap();
    assert_eq!((r.path.as_path(), r.placed), (at.as_path(), true));
    assert_eq!(git(&at, &["status", "--porcelain"]), "");

    // A fork lives in the clone root, laid out like any clone.
    let forks = c
        .fork(
            "renamed",
            &ForkOptions {
                names: vec!["copy".into()],
                ..Default::default()
            },
            &Silent,
        )
        .unwrap();
    assert_eq!(forks[0].path, c.clone_worktree("copy"));
    assert!(!forks[0].placed && forks[0].path.join("README").is_file());

    // Removed, nothing is left at the path; restored, it comes back there.
    std::fs::write(at.join("draft"), "x").unwrap();
    let force = RemoveOptions {
        force: true,
        ..Default::default()
    };
    c.remove("renamed", &force, &Silent).unwrap();
    assert!(crate::placed::is_empty(&at));
    let back = c.restore("renamed", None, &Silent).unwrap().clone;
    assert_eq!(back.path, at);
    assert_eq!(std::fs::read_to_string(at.join("draft")).unwrap(), "x");
    c.remove("renamed", &force, &Silent).unwrap();
    assert_eq!(c.gc(false).unwrap(), Vec::<String>::new());
}

#[test]
fn new_ls_and_status_never_measure_own_bytes() {
    let (_t, c) = repo();
    let measured = || crate::sizes::MEASURED.with(std::cell::Cell::get);
    let info = new(&c, "feat");
    assert_eq!(info.own_bytes, None);
    assert_eq!(c.list(true).unwrap()[0].own_bytes, None);
    c.status().unwrap();
    assert_eq!(measured(), 0);
    // `total_ms` runs to the return, as recorded for stats.
    // JSON parsing can be one ulp off.
    assert!((c.clone_meta("feat").unwrap().unwrap().total_ms - info.total_ms).abs() < 1e-6);

    assert_eq!(c.measure_due().unwrap(), 1);
    assert_eq!(c.list(true).unwrap()[0].own_bytes, Some(0));
    assert_eq!(c.measure_due().unwrap(), 0, "fresh: nothing to measure");
    assert_eq!(measured(), 1);
}

#[test]
fn prune_min_age_in_config_holds_a_young_merged_clone() {
    use crate::Verdict;
    use crate::prune::{Pr, PrState};

    let (_t, c) = repo();
    // `prune.min_age` set in the repo's config file, read back through
    // `Clove::open` as a fresh command would.
    std::fs::write(c.root.join(".clove.toml"), "[prune]\nmin_age = \"24h\"\n").unwrap();
    let mut c = Clove::open(&c.root).unwrap();
    c.state = _t.path().canonicalize().unwrap().join("state");
    c.config.clone_root = _t.path().canonicalize().unwrap().join("app.clove");
    c.config.base = "main".into();
    c.config.steps = vec![];
    c.config.env.clear();
    c.config.fetch = false;
    c.config.spare = false;
    c.config.copy = Some(vec![]);
    c.config.trash.keep_secs = 7 * 86_400;
    assert_eq!(c.config.prune.min_age_secs, 24 * 3600);

    let young = new(&c, "young");
    let old = new(&c, "old");
    // The old clone was created two days ago; the young one just now. Both
    // are clean, mounted, and quiet for over an hour, so only the age
    // separates them.
    let mut meta = c.clone_meta("old").unwrap().unwrap();
    meta.created_at = crate::util::now_unix() - 2 * 86_400;
    crate::repo::write_json(&c.clone_dir("old").join("meta.json"), &meta).unwrap();
    let checks = c
        .merge_checks_with(false, |asks| {
            let prs = asks
                .iter()
                .map(|(k, b)| {
                    let pr = Pr {
                        number: 7,
                        state: PrState::Merged,
                        head_oid: git(&c.root, &["rev-parse", b]),
                        title: String::new(),
                        url: String::new(),
                        attention: None,
                    };
                    (k.clone(), pr)
                })
                .collect();
            (prs, None)
        })
        .unwrap()
        .clones;
    let check = |n: &str| checks.iter().find(|m| m.clone == n).unwrap();
    let y = check("young");
    assert_eq!(y.verdict, Verdict::Keep, "{}", y.reason);
    assert!(
        y.reason.contains("kept until it is 1d old (prune.min_age)"),
        "{}",
        y.reason
    );
    assert_eq!(y.held_until, Some(young.created_at + 24 * 3600));
    let o = check("old");
    assert_eq!(o.verdict, Verdict::Prune, "{}", o.reason);
    assert_eq!(o.held_until, None);
    assert!(old.mounted);

    // Quiet for over an hour (after the check, whose git status touches
    // the index), so auto-prune's idle rule holds neither back.
    for name in ["young", "old"] {
        let admin = c.clone_admin(name);
        for p in [
            c.clone_dir(name),
            admin.join("index"),
            admin.join("HEAD"),
            admin.join("logs").join("HEAD"),
        ] {
            let out = crate::util::command("touch")
                .args(["-t", "202001010000"])
                .arg(&p)
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "touch {}: {}",
                p.display(),
                String::from_utf8_lossy(&out.stderr)
            );
        }
    }

    // Auto-prune takes the old one and leaves the held one.
    let gone = c.auto_prune_checks(&checks, &Silent);
    assert_eq!(gone, ["old"], "{checks:?}");
    assert_eq!(c.clone_names().unwrap(), ["young"]);
}

/// Sets every clue of use clove reads for a clone to long ago.
fn backdate(c: &Clove, name: &str) {
    let admin = c.clone_admin(name);
    for p in [
        c.clone_dir(name),
        admin.join("index"),
        admin.join("HEAD"),
        admin.join("logs").join("HEAD"),
    ] {
        let out = crate::util::command("touch")
            .args(["-t", "202001010000"])
            .arg(&p)
            .output()
            .unwrap();
        assert!(out.status.success(), "touch {}", p.display());
    }
}

#[test]
fn idle_clones_are_unmounted_logged_and_skipped_at_login_until_used() {
    let (_t, mut c) = repo();
    let busy = new(&c, "busy");
    new(&c, "quiet");
    backdate(&c, "quiet");
    assert!(
        c.unmount_idle(&Silent).is_empty(),
        "mount.idle_after is off by default"
    );
    assert!(!c.stays_unmounted("quiet"));
    let flow = c.flows().into_iter().find(|f| f.id == "idle-unmount").unwrap();
    assert!(flow.off.is_some());

    c.config.mount.idle_after_secs = 3600;
    assert_eq!(c.unmount_idle(&Silent), ["quiet"]);
    assert!(!c.info("quiet", false).unwrap().mounted);
    assert!(c.info("busy", false).unwrap().mounted, "used just now");
    assert!(busy.path.join("README").exists());
    let h = &c.history()[0];
    assert_eq!(
        (h.by, &h.kind, h.name.as_str()),
        (By::IdleUnmount, &crate::history::Kind::Mount, "quiet")
    );
    assert!(
        h.reason.as_deref().unwrap().starts_with("quiet for "),
        "{:?}",
        h.reason
    );
    // The unmount itself is no use: at login it stays unmounted.
    assert!(c.idle_unmounted("quiet") && c.stays_unmounted("quiet"));
    assert!(!c.stays_unmounted("busy"));
    assert_eq!(c.last_removal("quiet").map(|e| e.name), None, "not a removal");

    let p = c.mount("quiet").unwrap();
    assert!(p.join("README").exists());
    assert!(!c.idle_unmounted("quiet"));
    let flow = c.flows().into_iter().find(|f| f.id == "idle-unmount").unwrap();
    assert!(
        flow.steps
            .iter()
            .flat_map(|s| &s.controls)
            .any(|k| k.name == "mount.idle_after" && k.value == "1h")
    );
}
