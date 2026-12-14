//! Synthetic logs in each source's format: no real session content.

use super::conv::{Item, Transcript};
use super::*;
use std::io::Write;

struct World {
    _t: tempfile::TempDir,
    home: PathBuf,
    root: PathBuf,
    clones: PathBuf,
}

fn world() -> World {
    let t = tempfile::tempdir().unwrap();
    let home = t.path().join("home");
    let root = t.path().join("w/repo");
    let clones = t.path().join("w/repo.clove");
    for d in [
        &home,
        &root,
        &clones.join("feat-a/repo"),
        &clones.join("feat-b/repo"),
    ] {
        std::fs::create_dir_all(d).unwrap();
    }
    World {
        _t: t,
        home,
        root,
        clones,
    }
}

impl World {
    fn env(&self) -> Env {
        Env {
            home: self.home.clone(),
            state: self.home.join("state"),
            days: 3650,
            roots: vec![self.clones.clone()],
            sources: vec![&claude::SOURCE, &codex::SOURCE, &pi::SOURCE],
        }
    }
    fn clone(&self, name: &str, branch: &str) -> CloneRef {
        CloneRef {
            name: name.into(),
            branch: Some(branch.into()),
            dir: self.clones.join(name),
            created_at: parse_time("2026-11-01T10:00:00Z"),
            past: vec![],
        }
    }
    fn dir(&self, name: &str) -> String {
        self.clones.join(name).join("repo").to_string_lossy().to_string()
    }
}

fn write(path: &Path, lines: &[serde_json::Value]) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .unwrap();
    for l in lines {
        writeln!(f, "{l}").unwrap();
    }
}

fn claude_line(ty: &str, cwd: &str, branch: &str, ts: &str, message: serde_json::Value) -> serde_json::Value {
    serde_json::json!({"type": ty, "cwd": cwd, "gitBranch": branch, "timestamp": ts, "sessionId": "s", "message": message})
}

fn claude_log(w: &World, project_cwd: &str, id: &str) -> PathBuf {
    w.home
        .join(".claude/projects")
        .join(claude::project_key(project_cwd))
        .join(format!("{id}.jsonl"))
}

/// A session that runs in feat-a, makes feat-b with `clove new`, and spawns a subagent.
fn claude_session(w: &World) -> PathBuf {
    let a = w.dir("feat-a");
    let log = claude_log(w, &a, "s-1");
    write(
        &log,
        &[
            claude_line(
                "user",
                &a,
                "feat-a",
                "2026-11-01T09:00:00Z",
                serde_json::json!({"role":"user","content":"add a widget"}),
            ),
            serde_json::json!({"type":"ai-title","aiTitle":"Widget work","sessionId":"s-1"}),
            claude_line(
                "assistant",
                &a,
                "feat-a",
                "2026-11-01T09:59:00Z",
                serde_json::json!({"role":"assistant","content":[
                    {"type":"text","text":"Making a **clone**."},
                    {"type":"tool_use","id":"t1","name":"Bash","input":{"command":"clove new feat-b --json"}}]}),
            ),
            claude_line(
                "user",
                &a,
                "feat-a",
                "2026-11-01T10:00:00Z",
                serde_json::json!({"role":"user","content":[{"type":"tool_result","tool_use_id":"t1",
                    "content": format!("{{\"path\": \"{}\"}}", w.dir("feat-b"))}]}),
            ),
            claude_line(
                "assistant",
                &a,
                "feat-a",
                "2026-11-01T10:01:00Z",
                serde_json::json!({"role":"assistant","content":[
                    {"type":"tool_use","id":"t2","name":"Agent","input":{"description":"Check the widget","prompt":"look"}}]}),
            ),
            serde_json::json!({"type":"user","cwd":a,"timestamp":"2026-11-01T10:02:00Z",
                "toolUseResult":{"agentId":"abc123"},
                "message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"t2","content":[{"type":"text","text":"all good"}]}]}}),
        ],
    );
    let sub = log.with_extension("").join("subagents/agent-abc123.jsonl");
    write(
        &sub,
        &[claude_line(
            "assistant",
            &w.dir("feat-b"),
            "feat-b",
            "2026-11-01T10:01:30Z",
            serde_json::json!({"role":"assistant","content":[{"type":"text","text":"checked"}]}),
        )],
    );
    std::fs::write(
        sub.with_extension("meta.json"),
        r#"{"agentType":"Explore","description":"Check the widget"}"#,
    )
    .unwrap();
    log
}

#[test]
fn claude_sessions_link_by_cwd_making_and_subagents() {
    let w = world();
    claude_session(&w);
    let env = w.env();
    let (idx, r) = Index::refresh(&env).unwrap();
    assert!(r.cold);
    assert_eq!(r.files, 2);
    let links = link(
        &idx,
        &env,
        &w.root,
        &[w.clone("feat-a", "feat-a"), w.clone("feat-b", "feat-b")],
    );
    let a = &links["feat-a"];
    assert_eq!(a.len(), 1);
    assert_eq!(a[0].strength, Strength::Strong);
    assert_eq!(a[0].session.title, "Widget work");
    let b = &links["feat-b"];
    assert_eq!(b.len(), 2, "{b:#?}");
    assert_eq!(b[0].strength, Strength::Made);
    assert_eq!(b[0].session.id, "s-1");
    let sub = b.iter().find(|l| l.session.kind.is_some()).unwrap();
    assert_eq!(sub.strength, Strength::Strong);
    assert_eq!(sub.session.title, "Check the widget");
    assert_eq!(sub.session.parent.as_deref(), Some("s-1"));
    assert_eq!(sub.session.parent_title.as_deref(), Some("Widget work"));
    // What feat-b is for: the subagent's description beats the maker's title.
    assert_eq!(best_title(b).unwrap().session.title, "Check the widget");
}

#[test]
fn a_warm_refresh_reads_only_appended_lines() {
    let w = world();
    let log = claude_session(&w);
    let env = w.env();
    Index::refresh(&env).unwrap();
    let (_, r) = Index::refresh(&env).unwrap();
    assert_eq!((r.read, r.bytes, r.cold), (0, 0, false));
    let main = w.root.to_string_lossy().to_string();
    let extra = claude_line(
        "user",
        &main,
        "feat-a",
        "2026-11-02T08:00:00Z",
        serde_json::json!({"role":"user","content":"one more"}),
    );
    write(&log, std::slice::from_ref(&extra));
    let (idx, r) = Index::refresh(&env).unwrap();
    assert_eq!(r.read, 1);
    assert_eq!(r.bytes, extra.to_string().len() as u64 + 1);
    let f = idx.sessions().find(|(_, _, f)| f.id == "s-1").unwrap().2;
    assert_eq!(f.prompts, 2);
    assert_eq!(f.last_at, parse_time("2026-11-02T08:00:00Z"));
    // A partial line waits for its newline.
    let mut h = std::fs::OpenOptions::new().append(true).open(&log).unwrap();
    write!(h, "{{\"type\":\"user\"").unwrap();
    let (idx2, _) = Index::refresh(&env).unwrap();
    let e = &idx2.files[&log.to_string_lossy().to_string()];
    assert!(e.offset < e.size);
}

#[test]
fn main_checkout_on_the_branch_is_medium_and_mentions_are_weak() {
    let w = world();
    let main = w.root.to_string_lossy().to_string();
    let log = claude_log(&w, &main, "s-2");
    let cmd = format!("ls {0}; cat {0}/x; rg y {0}", w.dir("feat-b"));
    write(
        &log,
        &[
            claude_line(
                "user",
                &main,
                "feat-a",
                "2026-11-03T09:00:00Z",
                serde_json::json!({"role":"user","content":"hi"}),
            ),
            claude_line(
                "assistant",
                &main,
                "feat-a",
                "2026-11-03T09:01:00Z",
                serde_json::json!({"role":"assistant","content":[
                    {"type":"tool_use","id":"a","name":"Bash","input":{"command":cmd}},
                    {"type":"tool_use","id":"b","name":"Bash","input":{"command":cmd}},
                    {"type":"tool_use","id":"c","name":"Read","input":{"file_path":format!("{}/f", w.dir("feat-b"))}}]}),
            ),
        ],
    );
    let env = w.env();
    let (idx, _) = Index::refresh(&env).unwrap();
    let links = link(
        &idx,
        &env,
        &w.root,
        &[w.clone("feat-a", "feat-a"), w.clone("feat-b", "feat-b")],
    );
    assert_eq!(links["feat-a"][0].strength, Strength::Medium);
    assert_eq!(links["feat-b"][0].strength, Strength::Weak);
    assert_eq!(links["feat-b"][0].why, "3 tool calls name it");
    assert!(best_title(&links["feat-b"]).is_none());
}

#[test]
fn a_renamed_clone_keeps_its_sessions() {
    let w = world();
    claude_session(&w);
    let env = w.env();
    let (idx, _) = Index::refresh(&env).unwrap();
    let mut c = w.clone("renamed", "feat-a");
    c.past.push(crate::repo::PastName {
        name: "feat-a".into(),
        dir: w.clones.join("feat-a"),
        branch: Some("feat-a".into()),
    });
    let links = link(&idx, &env, &w.root, &[c]);
    assert_eq!(links["renamed"][0].strength, Strength::Strong);
    assert!(links["renamed"][0].why.contains("as feat-a"));
}

#[test]
fn clove_new_names_from_command_lines() {
    assert_eq!(clove_new_names("clove new feat/x --json"), vec!["feat-x"]);
    assert_eq!(clove_new_names("cd a && clove new -b origin/main y"), vec!["y"]);
    assert_eq!(clove_new_names("clove new z --name custom"), vec!["custom"]);
    assert_eq!(clove_new_names("clove fork src a b"), vec!["a", "b"]);
    assert_eq!(clove_new_names("clove new pr:12"), Vec::<String>::new());
    assert_eq!(clove_new_names("clove ls"), Vec::<String>::new());
    assert_eq!(
        clove_new_names(r#"{"command":"clove new \"q\" --json"}"#),
        vec!["q"]
    );
}

#[test]
fn times_parse_as_utc() {
    assert_eq!(parse_time("1970-01-02T00:00:00Z"), 0);
    assert_eq!(parse_time("2026-11-28T00:00:00.5Z"), 1_795_824_000);
    assert_eq!(parse_time("2026-11-28 00:00:00+00:00"), 1_795_824_000);
    assert_eq!(parse_time("0001-01-01 00:00:00+00:00"), 0);
}

#[test]
fn claude_conversation_pages_and_pairs_results() {
    let w = world();
    let log = claude_session(&w);
    let reader = claude::SOURCE.conversation.unwrap();
    let t = Transcript::with(&log, reader).unwrap();
    assert_eq!(t.len(), 5);
    let all = t.page(None, 100).unwrap();
    let kinds: Vec<&str> = all
        .items
        .iter()
        .map(|i| match i {
            Item::User { .. } => "user",
            Item::Assistant { .. } => "assistant",
            Item::Tool { .. } => "tool",
            Item::Thinking { .. } => "thinking",
            Item::Note { .. } => "note",
        })
        .collect();
    assert_eq!(kinds, ["user", "assistant", "tool", "tool"]);
    match &all.items[3] {
        Item::Tool {
            name,
            input,
            result,
            agent,
            ..
        } => {
            assert_eq!(name, "Agent");
            assert_eq!(input, "Check the widget");
            assert_eq!(result.as_deref(), Some("all good"));
            assert_eq!(agent.as_deref(), Some("agent-abc123"));
        }
        i => panic!("{i:?}"),
    }
    // The last two lines alone: the call, its result found past the page end.
    let p = t.page(None, 2).unwrap();
    assert_eq!((p.start, p.end, p.total), (3, 5, 5));
    assert!(matches!(&p.items[0], Item::Tool { result: Some(r), .. } if r == "all good"));
    // A page that ends before its call's result still finds it.
    let p = t.page(Some(2), 1).unwrap();
    assert!(matches!(&p.items[1], Item::Tool { result: Some(r), .. } if r.contains("feat-b")));
}

#[test]
fn last_items_counts_what_shows_not_lines() {
    let w = world();
    let log = claude_session(&w);
    let t = Transcript::with(&log, claude::SOURCE.conversation.unwrap()).unwrap();
    // The last line is only the Agent call's result: the last line alone shows nothing.
    assert!(t.page(None, 1).unwrap().items.is_empty());
    let p = t.last_items(1).unwrap();
    assert!(
        matches!(&p.items[..], [Item::Tool { name, result: Some(r), .. }] if name == "Agent" && r == "all good")
    );
    let p = t.last_items(3).unwrap();
    assert!(matches!(&p.items[0], Item::Assistant { .. }));
    assert_eq!(p.items.len(), 3);
    assert_eq!(t.last_items(99).unwrap().items.len(), 4);
    assert!(t.last_items(0).unwrap().items.is_empty());
}

#[test]
fn conversation_tail_after_a_line() {
    let w = world();
    let log = claude_session(&w);
    let mut t = Transcript::with(&log, claude::SOURCE.conversation.unwrap()).unwrap();
    // From line 3 on: the Agent call, its result read from the next line.
    let p = t.after(3, 100).unwrap();
    assert_eq!((p.start, p.end, p.total), (3, 5, 5));
    assert!(matches!(&p.items[0], Item::Tool { result: Some(r), .. } if r == "all good"));
    // Past the end: empty, not an error.
    let p = t.after(9, 10).unwrap();
    assert_eq!((p.start, p.end, p.items.len()), (5, 5, 0));
    // A line appended later shows up from the old end.
    let mut f = std::fs::OpenOptions::new().append(true).open(&log).unwrap();
    writeln!(
        f,
        "{}",
        claude_line(
            "user",
            &w.dir("feat-a"),
            "feat-a",
            "2026-11-01T10:09:00Z",
            serde_json::json!({"role":"user","content":"and now?"}),
        )
    )
    .unwrap();
    assert!(t.grow().unwrap());
    let p = t.after(5, 10).unwrap();
    assert_eq!((p.start, p.end, p.total), (5, 6, 6));
    assert!(matches!(&p.items[..], [Item::User { text, .. }] if text == "and now?"));
}

#[test]
fn appended_reads_only_the_new_lines() {
    let w = world();
    let log = claude_session(&w);
    let mut t = Transcript::with(&log, claude::SOURCE.conversation.unwrap()).unwrap();
    assert!(t.appended(5).unwrap().is_none());
    let line = |text: &str, at: &str| {
        claude_line(
            "user",
            &w.dir("feat-a"),
            "feat-a",
            at,
            serde_json::json!({"role":"user","content": text}),
        )
    };
    let mut f = std::fs::OpenOptions::new().append(true).open(&log).unwrap();
    writeln!(f, "{}", line("one", "2026-11-01T10:10:00Z")).unwrap();
    writeln!(f, "{}", line("two", "2026-11-01T10:11:00Z")).unwrap();
    // A half-written line waits for its newline.
    write!(f, "{{\"type\":\"user\"").unwrap();
    f.flush().unwrap();
    let p = t.appended(5).unwrap().unwrap();
    assert_eq!((p.start, p.end, p.total), (5, 7, 7));
    let texts: Vec<_> = p
        .items
        .iter()
        .map(|i| match i {
            Item::User { text, .. } => text.as_str(),
            _ => "?",
        })
        .collect();
    assert_eq!(texts, ["one", "two"]);
    assert!(t.appended(7).unwrap().is_none());
}

#[test]
fn watch_log_fires_on_append() {
    let w = world();
    let log = claude_session(&w);
    let (tx, rx) = std::sync::mpsc::channel();
    let _watch = conv::watch_log(&log, std::time::Duration::from_millis(50), move || {
        let _ = tx.send(());
    })
    .unwrap();
    // A new stream can replay the log's creation: let it pass first.
    std::thread::sleep(std::time::Duration::from_millis(600));
    while rx.try_recv().is_ok() {}
    // macOS reports a write when the file closes, as agents' appends do.
    let seen = (0..10).any(|_| {
        let mut f = std::fs::OpenOptions::new().append(true).open(&log).unwrap();
        writeln!(f, "{{}}").unwrap();
        drop(f);
        rx.recv_timeout(std::time::Duration::from_millis(700)).is_ok()
    });
    assert!(seen);
}

#[test]
fn existing_paths_stay_under_the_folder() {
    let t = tempfile::tempdir().unwrap();
    let cwd = t.path().join("repo");
    std::fs::create_dir_all(cwd.join("src")).unwrap();
    std::fs::write(cwd.join("src/a.rs"), "").unwrap();
    std::fs::write(t.path().join("outside.rs"), "").unwrap();
    let ask = [
        "src/a.rs",
        "src/a.rs:12:3",
        "src/b.rs",
        "../outside.rs",
        "src",
        "",
    ]
    .map(String::from);
    let base = cwd.canonicalize().unwrap();
    let found = conv::existing_paths(&cwd, &ask);
    let given: Vec<&str> = found.iter().map(|(p, _)| p.as_str()).collect();
    assert_eq!(given, ["src/a.rs", "src/a.rs:12:3", "src"]);
    assert_eq!(found[1].1, base.join("src/a.rs"));
    let abs = cwd.join("src/a.rs").to_string_lossy().to_string();
    assert_eq!(
        conv::existing_paths(&cwd, std::slice::from_ref(&abs)),
        [(abs, base.join("src/a.rs"))]
    );
}

#[test]
fn claude_resume_runs_in_the_project_folder() {
    let w = world();
    claude_session(&w);
    let env = w.env();
    let (idx, _) = Index::refresh(&env).unwrap();
    let (s, f) = find(&idx, &env, "agent-abc").unwrap();
    let r = resume_plan(&idx, &s, &f).unwrap();
    assert_eq!(r.program, "claude");
    assert_eq!(r.args, ["--resume", "s-1"]);
    assert_eq!(r.cwd, PathBuf::from(w.dir("feat-a")));
    assert!(r.shell().starts_with("cd "));
    // Its folder gone: refused, not started elsewhere.
    std::fs::remove_dir_all(w.clones.join("feat-a")).unwrap();
    assert!(r.ready().unwrap_err().to_string().contains("is gone"));
}

#[test]
fn claude_pid_files_say_what_runs() {
    let w = world();
    let dir = w.home.join(".claude/sessions");
    std::fs::create_dir_all(&dir).unwrap();
    let me = std::process::id() as i32;
    std::fs::write(
        dir.join(format!("{me}.json")),
        format!(r#"{{"pid":{me},"sessionId":"s-1","status":"busy"}}"#),
    )
    .unwrap();
    // A pid that can't exist: left by a crash.
    std::fs::write(dir.join("x.json"), r#"{"pid":2147483000,"sessionId":"s-9"}"#).unwrap();
    let live = (claude::SOURCE.live.unwrap())(&w.home.join(".claude"));
    assert_eq!(live["s-1"].status.as_deref(), Some("busy"));
    assert!(!live.contains_key("s-9"));
}

fn codex_session(w: &World) -> PathBuf {
    let b = w.dir("feat-b");
    let log = w.home.join(
        ".codex/sessions/2026/11/01/rollout-2026-11-01T09-00-00-11111111-2222-3333-4444-555555555555.jsonl",
    );
    write(
        &log,
        &[
            serde_json::json!({"timestamp":"2026-11-01T09:00:00Z","type":"session_meta",
                "payload":{"id":"11111111-2222-3333-4444-555555555555","cwd":b,"git":{"branch":"feat-b"}}}),
            serde_json::json!({"timestamp":"2026-11-01T09:00:01Z","type":"response_item",
                "payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"<environment_context>x</environment_context>"}]}}),
            serde_json::json!({"timestamp":"2026-11-01T09:00:02Z","type":"response_item",
                "payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"speed it up"}]}}),
            serde_json::json!({"timestamp":"2026-11-01T09:00:03Z","type":"response_item",
                "payload":{"type":"function_call","name":"shell","call_id":"c1","arguments":"{\"cmd\":\"cargo test\"}"}}),
            serde_json::json!({"timestamp":"2026-11-01T09:00:04Z","type":"response_item",
                "payload":{"type":"function_call_output","call_id":"c1","output":"ok\n3 passed"}}),
            serde_json::json!({"timestamp":"2026-11-01T09:00:05Z","type":"response_item",
                "payload":{"type":"message","role":"assistant","content":[{"type":"output_text","text":"Done."}]}}),
        ],
    );
    std::fs::write(
        w.home.join(".codex/session_index.jsonl"),
        "{\"id\":\"11111111-2222-3333-4444-555555555555\",\"thread_name\":\"Faster tests\",\"updated_at\":\"x\"}\n",
    )
    .unwrap();
    log
}

#[test]
fn codex_sessions_link_read_and_resume() {
    let w = world();
    let log = codex_session(&w);
    let env = w.env();
    let (idx, _) = Index::refresh(&env).unwrap();
    let links = link(&idx, &env, &w.root, &[w.clone("feat-b", "feat-b")]);
    let l = &links["feat-b"][0];
    assert_eq!(
        (l.session.source.as_str(), l.strength),
        ("codex", Strength::Strong)
    );
    assert_eq!(l.session.title, "Faster tests");
    assert_eq!(l.session.prompts, 1);
    let (s, f) = find(&idx, &env, "11111111").unwrap();
    let r = resume_plan(&idx, &s, &f).unwrap();
    assert_eq!((r.program.as_str(), r.args[0].as_str()), ("codex", "resume"));
    let t = Transcript::with(&log, codex::SOURCE.conversation.unwrap()).unwrap();
    let p = t.page(None, 50).unwrap();
    assert_eq!(p.items.len(), 3, "{:#?}", p.items);
    assert!(
        matches!(&p.items[1], Item::Tool { input, result: Some(r), result_lines: 2, .. } if input == "cargo test" && r.contains("3 passed"))
    );
}

#[test]
fn pi_sessions_link_read_and_resume() {
    let w = world();
    let a = w.dir("feat-a");
    let log = w
        .home
        .join(".pi/agent/sessions/--w-repo.clove-feat-a-repo--/2026-11-01T09-00-00-000Z_aaaa-bbbb.jsonl");
    write(
        &log,
        &[
            serde_json::json!({"type":"session","version":3,"id":"aaaa-bbbb","timestamp":"2026-11-01T09:00:00Z","cwd":a}),
            serde_json::json!({"type":"session_info","id":"i","name":"Tidy the docs","timestamp":"2026-11-01T09:00:01Z"}),
            serde_json::json!({"type":"message","id":"m1","timestamp":"2026-11-01T09:00:02Z",
                "message":{"role":"user","content":[{"type":"text","text":"tidy up"}]}}),
            serde_json::json!({"type":"message","id":"m2","timestamp":"2026-11-01T09:00:03Z",
                "message":{"role":"assistant","content":[{"type":"thinking","thinking":"hmm"},
                    {"type":"toolCall","id":"k1","name":"read","arguments":{"path":"README.md"}}]}}),
            serde_json::json!({"type":"message","id":"m3","timestamp":"2026-11-01T09:00:04Z",
                "message":{"role":"toolResult","toolCallId":"k1","toolName":"read","isError":false,"content":[{"type":"text","text":"# Title"}]}}),
        ],
    );
    let env = w.env();
    let (idx, _) = Index::refresh(&env).unwrap();
    let links = link(&idx, &env, &w.root, &[w.clone("feat-a", "feat-a")]);
    let l = &links["feat-a"][0];
    assert_eq!((l.session.source.as_str(), l.strength), ("pi", Strength::Strong));
    assert_eq!(l.session.title, "Tidy the docs");
    let (s, f) = find(&idx, &env, "aaaa-bbbb").unwrap();
    let r = resume_plan(&idx, &s, &f).unwrap();
    assert_eq!(
        r.args,
        ["--session".to_string(), log.to_string_lossy().to_string()]
    );
    let t = Transcript::with(&log, pi::SOURCE.conversation.unwrap()).unwrap();
    let p = t.page(None, 50).unwrap();
    assert_eq!(p.items.len(), 3);
    assert!(
        matches!(&p.items[2], Item::Tool { input, result: Some(r), .. } if input == "README.md" && r == "# Title")
    );
}

#[test]
fn codex_exec_code_shows_its_command() {
    let line = serde_json::json!({"timestamp":"2026-11-01T09:00:03Z","type":"response_item",
        "payload":{"type":"custom_tool_call","name":"exec","call_id":"c9",
            "input":"text(await tools.exec_command({cmd:\"git status \\\"x\\\"\", yield_time_ms: 10}))"}});
    let ev = (codex::SOURCE.conversation.unwrap().parse)(line.to_string().as_bytes());
    assert!(matches!(&ev[0], conv::Ev::Item(Item::Tool { input, .. }) if input == "git status \"x\""));
}

#[test]
fn every_source_is_its_agents() {
    for a in crate::agents::AGENTS {
        if let Some(s) = a.sessions {
            assert_eq!(s.id, a.id);
            assert!(a.glyph.is_some_and(|g| g.chars().count() == 1), "{}", a.id);
            assert!(a.icon.is_some(), "{}", a.id);
        }
    }
}

#[test]
fn old_logs_are_skipped_and_dropped() {
    let w = world();
    let log = claude_session(&w);
    let mut env = w.env();
    Index::refresh(&env).unwrap();
    let old = std::time::SystemTime::now() - std::time::Duration::from_secs(40 * 86_400);
    std::fs::File::options()
        .write(true)
        .open(&log)
        .unwrap()
        .set_modified(old)
        .unwrap();
    env.days = 30;
    let (idx, _) = Index::refresh(&env).unwrap();
    assert!(!idx.files.contains_key(&log.to_string_lossy().to_string()));
}

#[test]
fn claude_subagent_logs_show_though_all_sidechain() {
    let parse = claude::SOURCE.conversation.unwrap().parse;
    let line = |extra: &str| {
        format!(
            r#"{{"type":"assistant","isSidechain":true,{extra}"timestamp":"2026-11-01T10:00:00Z","message":{{"role":"assistant","content":[{{"type":"text","text":"hi"}}]}}}}"#
        )
    };
    // A subagent's own log names the agent on every line.
    assert_eq!(parse(line(r#""agentId":"abc123","#).as_bytes()).len(), 1);
    // Inline in its parent's log, the subagent's turns stay out of the parent.
    assert!(parse(line("").as_bytes()).is_empty());
}
