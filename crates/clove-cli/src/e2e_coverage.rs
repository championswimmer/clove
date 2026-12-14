//! Every visible command and flag runs in some `tests/e2e/*.yaml` scenario.
//! Only parses the YAML, so it runs with plain `cargo test`.

use crate::args::Cli;
use clap::parser::ValueSource;
use clap::{ArgMatches, Command, CommandFactory};
use std::collections::BTreeSet;

const DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/e2e");
const README: &str = "crates/clove-cli/tests/e2e/README.md";

/// Commands and flags no scenario can drive, and why. Keep it short: a fake
/// on PATH (`bin:` in a scenario) or an env variable usually does the job.
const UNTESTED: &[(&str, &str)] = &[
    ("clove tui", "interactive: needs a terminal"),
    ("clove machines install", "downloads a release from GitHub"),
];

#[derive(Default)]
struct Seen {
    commands: BTreeSet<String>,
    flags: BTreeSet<String>,
}

fn visible(cmd: &Command) -> impl Iterator<Item = &Command> {
    cmd.get_subcommands()
        .filter(|c| !c.is_hide_set() && c.get_name() != "help")
}

fn flag_name(a: &clap::Arg) -> Option<String> {
    if a.is_positional() || a.is_hide_set() || matches!(a.get_id().as_str(), "help" | "version") {
        return None;
    }
    a.get_long()
        .map(|l| format!("--{l}"))
        .or_else(|| a.get_short().map(|s| format!("-{s}")))
}

/// Every visible command (`clove service install`) and flag (`clove new --base`).
fn universe(cmd: &Command, path: &str, out: &mut Seen) {
    for a in cmd.get_arguments() {
        if let Some(f) = flag_name(a)
            && (a.is_global_set() == (path == "clove"))
        {
            out.flags.insert(format!("{path} {f}"));
        }
    }
    for sub in visible(cmd) {
        let p = format!("{path} {}", sub.get_name());
        out.commands.insert(p.clone());
        universe(sub, &p, out);
    }
}

fn record(cmd: &Command, m: &ArgMatches, path: &str, out: &mut Seen) {
    for a in cmd.get_arguments() {
        if let Some(f) = flag_name(a)
            && m.value_source(a.get_id().as_str()) == Some(ValueSource::CommandLine)
        {
            let at = if a.is_global_set() { "clove" } else { path };
            out.flags.insert(format!("{at} {f}"));
        }
    }
    if let Some((name, sm)) = m.subcommand()
        && let Some(sub) = cmd.find_subcommand(name)
    {
        let p = format!("{path} {}", sub.get_name());
        out.commands.insert(p.clone());
        record(sub, sm, &p, out);
    }
}

/// A command line clap rejects (a scenario checking a usage error) still
/// counts for the commands and flags it names.
fn record_names(mut cmd: &Command, args: &[String], out: &mut Seen) {
    let mut path = "clove".to_string();
    for a in args.iter().filter(|a| !a.starts_with('-')) {
        let Some(sub) = cmd.find_subcommand(a) else { break };
        path = format!("{path} {}", sub.get_name());
        out.commands.insert(path.clone());
        cmd = sub;
    }
    for a in args.iter().filter(|a| a.starts_with('-')) {
        let given = a.split('=').next().unwrap_or(a);
        if let Some(arg) = cmd.get_arguments().find(|x| {
            flag_name(x).is_some()
                && (x.get_long().map(|l| format!("--{l}")).as_deref() == Some(given)
                    || x.get_short().map(|s| format!("-{s}")).as_deref() == Some(given))
        }) {
            let at = if arg.is_global_set() {
                "clove"
            } else {
                path.as_str()
            };
            out.flags.insert(format!("{at} {}", flag_name(arg).unwrap()));
        }
    }
}

/// `${var}` stands for a value only the run knows; any value parses as text
/// or a number.
fn placeholder(word: &str) -> String {
    let mut out = String::new();
    let mut rest = word;
    while let Some(i) = rest.find("${") {
        out.push_str(&rest[..i]);
        let Some(end) = rest[i..].find('}') else { break };
        out.push('1');
        rest = &rest[i + end + 1..];
    }
    out + rest
}

/// Splits a shell line into words and operators, enough to find what follows
/// `clove`: quotes, `&&`, `|`, `;`, redirections, `$(`.
fn words(line: &str) -> Vec<Option<String>> {
    let mut out = vec![];
    let mut word = String::new();
    let mut in_word = false;
    let mut chars = line.chars().peekable();
    let end = |out: &mut Vec<Option<String>>, word: &mut String, in_word: &mut bool| {
        if *in_word {
            out.push(Some(std::mem::take(word)));
            *in_word = false;
        }
    };
    while let Some(c) = chars.next() {
        match c {
            '\'' | '"' => {
                in_word = true;
                for q in chars.by_ref() {
                    if q == c {
                        break;
                    }
                    word.push(q);
                }
            }
            '\\' => {
                if let Some(n) = chars.next()
                    && n != '\n'
                {
                    word.push(n);
                    in_word = true;
                }
            }
            '$' if chars.peek() == Some(&'(') => {
                chars.next();
                end(&mut out, &mut word, &mut in_word);
                out.push(None);
            }
            '>' | '<' => {
                // `2>` is a redirection, not an argument.
                if in_word && word.chars().all(|d| d.is_ascii_digit()) {
                    word.clear();
                    in_word = false;
                }
                end(&mut out, &mut word, &mut in_word);
                out.push(None);
                // The target is no argument either.
                while chars.peek().is_some_and(|c| matches!(c, '>' | '&' | ' ')) {
                    chars.next();
                }
                while chars
                    .peek()
                    .is_some_and(|c| !c.is_whitespace() && !matches!(c, ';' | '&' | '|' | ')'))
                {
                    chars.next();
                }
            }
            ';' | '&' | '|' | '(' | ')' | '`' | '\n' => {
                end(&mut out, &mut word, &mut in_word);
                out.push(None);
            }
            c if c.is_whitespace() => end(&mut out, &mut word, &mut in_word),
            c => {
                word.push(c);
                in_word = true;
            }
        }
    }
    end(&mut out, &mut word, &mut in_word);
    out
}

/// The argument lists of each `clove` call in a shell line.
fn clove_calls(line: &str) -> Vec<Vec<String>> {
    let w = words(line);
    let mut calls = vec![];
    for (i, word) in w.iter().enumerate() {
        let Some(word) = word else { continue };
        if word == "clove" || word.ends_with("/clove") {
            calls.push(w[i + 1..].iter().map_while(|x| x.clone()).collect());
        }
    }
    calls
}

fn scenario_lines() -> Vec<(String, String)> {
    let mut files: Vec<_> = std::fs::read_dir(DIR)
        .expect("tests/e2e")
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "yaml") && !p.ends_with("fixtures.yaml"))
        .collect();
    files.sort();
    let mut lines = vec![];
    for f in files {
        let text = std::fs::read_to_string(&f).unwrap();
        let doc: serde_norway::Value =
            serde_norway::from_str(&text).unwrap_or_else(|e| panic!("{}: {e}", f.display()));
        let name = f.file_name().unwrap().to_string_lossy().to_string();
        for step in doc["steps"].as_sequence().into_iter().flatten() {
            for key in ["run", "sh", "spawn"] {
                if let Some(s) = step.get(key).and_then(|v| v.as_str()) {
                    lines.push((name.clone(), s.to_string()));
                }
            }
        }
    }
    lines
}

fn seen() -> Seen {
    let mut root = Cli::command();
    root.build();
    let mut out = Seen::default();
    for (_, line) in scenario_lines() {
        for args in clove_calls(&line) {
            let args: Vec<String> = args.iter().map(|a| placeholder(a)).collect();
            let argv = std::iter::once("clove".to_string()).chain(args.iter().cloned());
            match root.clone().try_get_matches_from(argv) {
                Ok(m) => record(&root, &m, "clove", &mut out),
                Err(_) => record_names(&root, &args, &mut out),
            }
        }
    }
    out
}

fn all() -> Seen {
    let mut root = Cli::command();
    root.build();
    let mut out = Seen::default();
    universe(&root, "clove", &mut out);
    out
}

#[test]
fn every_command_and_flag_runs_in_a_scenario() {
    let (all, seen) = (all(), seen());
    let untested: BTreeSet<&str> = UNTESTED.iter().map(|(c, _)| *c).collect();
    let missing = |set: &BTreeSet<String>, seen: &BTreeSet<String>| -> Vec<String> {
        set.iter()
            .filter(|c| !seen.contains(*c) && !untested.contains(c.as_str()))
            .cloned()
            .collect()
    };
    let (commands, flags) = (
        missing(&all.commands, &seen.commands),
        missing(&all.flags, &seen.flags),
    );
    assert!(
        commands.is_empty() && flags.is_empty(),
        "no e2e scenario runs these commands {commands:?} or passes these flags {flags:?}.\n\
         Add a step that does to a scenario in crates/clove-cli/tests/e2e/ (format: {README}); \
         a unit test alone isn't enough for a command or a flag."
    );
    for u in &untested {
        assert!(
            all.commands.contains(*u) || all.flags.contains(*u),
            "UNTESTED lists {u:?}, which is no command or flag"
        );
        assert!(
            !seen.commands.contains(*u) && !seen.flags.contains(*u),
            "a scenario covers {u:?} now: remove it from UNTESTED"
        );
    }
}

#[test]
fn finds_clove_calls_in_shell_lines() {
    let calls = clove_calls(
        "clove new feat/cd --json && clove cd feat-cd 2>/dev/null; x=$(clove path a) \
         ${tmp}/c/bin/clove upgrade --check | grep 'clove ls'",
    );
    assert_eq!(
        calls,
        [
            vec!["new", "feat/cd", "--json"],
            vec!["cd", "feat-cd"],
            vec!["path", "a"],
            vec!["upgrade", "--check"],
        ]
    );
}
