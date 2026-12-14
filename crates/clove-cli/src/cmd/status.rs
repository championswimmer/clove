use crate::args::Cli;
use crate::brand;
use crate::ctx::Ctx;
use crate::output;
use crate::render::*;
use anstream::println;
use anyhow::Result;
use clap::CommandFactory;
use std::io::IsTerminal;

pub fn status(ctx: &Ctx) -> Result<()> {
    let c = ctx.repo()?;
    let s = c.status()?;
    if ctx.json {
        return output::emit(&s);
    }
    println!("{}  {}", paint(BOLD, &s.name), paint(DIM, tilde(&s.root)));
    match &s.golden {
        Some(g) => {
            let behind = match g.behind {
                Some(0) => paint(GREEN, format!("up to date with {}", g.meta.base)),
                Some(n) => paint(YELLOW, format!("{n} behind {}", g.meta.base)),
                None => paint(DIM, "?"),
            };
            println!(
                "  golden  gen {} · {} · {} old · {} · {}",
                g.meta.generation,
                &g.meta.commit[..10],
                clove_core::util::human_age(g.age_secs),
                behind,
                clove_core::util::human_bytes(g.image_bytes)
            );
            if !g.meta.failed_steps.is_empty() {
                println!(
                    "  {} built without {}: their warm failed {}",
                    paint(YELLOW, "!"),
                    g.meta.failed_steps.join(", "),
                    paint(DIM, "(clove doctor)")
                );
            }
        }
        None => println!("  golden  {}", paint(YELLOW, "not built (clove init)")),
    }
    if let Some(f) = &s.freshness {
        let p = &c.config.refresh;
        let policy = paint(
            DIM,
            format!(
                "(stale when a step's inputs change, or after {} or {} commits; auto refresh {})",
                clove_core::util::human_age(p.max_age_secs),
                p.max_behind,
                if p.auto { "on" } else { "off" }
            ),
        );
        let state = match (&f.refreshing, &f.reason) {
            (Some(pid), _) => paint(CYAN, format!("refreshing now (pid {pid})")),
            (None, Some(why)) => paint(YELLOW, format!("stale: {why}")),
            (None, None) => paint(GREEN, "fresh"),
        };
        println!("  fresh   {state} {policy}");
        if let (Some(at), None) = (f.cancelled_at, &f.refreshing) {
            println!(
                "          {}",
                paint(
                    DIM,
                    format!(
                        "auto refresh paused: a refresh was cancelled {} ago and the base hasn't moved since",
                        clove_core::util::human_age(clove_core::util::now_unix().saturating_sub(at))
                    )
                )
            );
        }
    }
    if let Some(p) = &s.refresh {
        let note = if p.cancelling {
            "cancelling…"
        } else {
            "clove refresh --cancel stops it"
        };
        println!(
            "  build   {} {}",
            paint(CYAN, p.describe()),
            paint(DIM, format!("({note})"))
        );
        for line in refresh_steps(p) {
            println!("          {line}");
        }
    }
    if !s.copy.is_empty() {
        println!(
            "  local   {} {}",
            s.copy.join(", "),
            paint(DIM, "(gitignored, copied into each clone)")
        );
    }
    let names: Vec<_> = s.steps.iter().map(|x| x.name.as_str()).collect();
    println!(
        "  steps   {}{}",
        if names.is_empty() {
            "none".into()
        } else {
            names.join(", ")
        },
        paint(DIM, if s.steps_detected { " (detected)" } else { "" })
    );
    if s.steps_detected {
        let plan = clove_core::detect::plan(&c.root, c.config.nested_installs);
        let covered = |d: &String| {
            let prefix = format!("{d}/");
            c.config
                .steps
                .iter()
                .any(|st| st.watch.iter().any(|w| w.starts_with(&prefix)))
        };
        let skipped: Vec<String> = plan
            .skipped_installs
            .iter()
            .chain(&plan.unreadable_locks)
            .filter(|d| !covered(d))
            .cloned()
            .collect();
        if !skipped.is_empty() {
            println!(
                "  {} {} nested project{} without dependencies in clones: {} {}",
                paint(YELLOW, "!"),
                skipped.len(),
                plural(skipped.len()),
                skipped.join(", "),
                paint(DIM, "(clove doctor)")
            );
        }
    }
    println!(
        "  clones  {} ({} mounted) in {}",
        s.clones,
        s.mounted,
        paint(DIM, tilde(&s.clone_root))
    );
    let t = &s.trash;
    if t.keep_secs == 0 {
        println!("  trash   {}", paint(DIM, "off (trash.keep = 0)"));
    } else if t.entries > 0 || t.disk_low {
        let low = if t.disk_low {
            paint(YELLOW, " · disk low, oldest go first")
        } else {
            String::new()
        };
        println!(
            "  trash   {} removed clone{} · {} · kept {}{low} {}",
            t.entries,
            plural(t.entries),
            clove_core::util::human_bytes(t.bytes),
            clove_core::util::human_age(t.keep_secs),
            paint(DIM, "(clove trash)")
        );
    }
    Ok(())
}

/// `clove` with no command: the mark, where this repo stands, and what to type next.
pub fn home(ctx: &Ctx) -> Result<()> {
    if !std::io::stdout().is_terminal() || ctx.json {
        Cli::command().print_help()?;
        return Ok(());
    }
    println!();
    for line in brand::banner_lines() {
        println!("  {line}");
    }
    println!(
        "  {}",
        paint(DIM, "copy-on-write git worktrees, ready in a second")
    );
    println!();
    let hint =
        |cmd: &str, what: &str| println!("  {}  {}", paint(BOLD, format!("{cmd:<22}")), paint(DIM, what));
    match ctx.repo() {
        Ok(c) => match c.status() {
            Ok(s) if s.golden.is_some() => {
                let fresh = match &s.freshness {
                    Some(f) if f.refreshing.is_some() => paint(CYAN, "refreshing"),
                    Some(f) if f.stale => paint(YELLOW, "stale"),
                    _ => paint(GREEN, "fresh"),
                };
                println!(
                    "  {}  golden {fresh} · {} clone{} ({} mounted)",
                    paint(BOLD, &s.name),
                    s.clones,
                    plural(s.clones),
                    s.mounted
                );
                println!();
                hint("clove new <branch>", "a ready worktree");
                hint("clove ls", "your clones");
                hint("clove tui", "browse and manage them");
            }
            _ => {
                println!(
                    "  {}  {}",
                    paint(BOLD, &c.name),
                    paint(DIM, "no golden image yet")
                );
                println!();
                hint("clove init", "build it once (a few minutes on a big repo)");
                hint("clove doctor", "check the setup first");
            }
        },
        Err(_) => {
            hint("cd <repo> && clove init", "set up a repository");
            hint("clove tui", "browse repos you already set up");
        }
    }
    println!();
    println!("  {}", paint(DIM, "clove --help for every command"));
    Ok(())
}
