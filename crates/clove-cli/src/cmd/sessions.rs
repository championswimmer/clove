use crate::args::{SessionsArgs, SessionsCmd};
use crate::ctx::Ctx;
use crate::output;
use crate::render::*;
use anstream::{eprintln, println};
use anyhow::{Context, Result, bail};
use clove_core::sessions;
use std::io::IsTerminal;

pub fn sessions(ctx: &Ctx, a: &SessionsArgs) -> Result<()> {
    match &a.action {
        None => list(ctx, a.clone.as_deref(), a.all),
        Some(SessionsCmd::Show { id, last, full }) => show(ctx, id, *last, *full),
        Some(SessionsCmd::Resume { id, dry_run }) => resume(ctx, id, *dry_run),
    }
}

fn list(ctx: &Ctx, clone: Option<&str>, all: bool) -> Result<()> {
    let c = ctx.repo()?;
    let only: Option<String> = match (clone, all) {
        (_, true) => None,
        (Some(q), _) => Some(c.resolve(q)?),
        (None, false) => c.resolve(".").ok(),
    };
    let (mut links, stats) = c.sessions()?;
    if let Some(n) = &only {
        links.retain(|k, _| k == n);
    }
    if ctx.verbose {
        eprintln!(
            "{}",
            paint(
                DIM,
                format!(
                    "{} logs, {} read ({}), {} in {}",
                    stats.files,
                    stats.read,
                    clove_core::util::human_bytes(stats.bytes),
                    if stats.cold { "first scan" } else { "refresh" },
                    secs(stats.ms)
                )
            )
        );
    }
    if ctx.json {
        return match &only {
            Some(n) => output::emit(&links.remove(n).unwrap_or_default()),
            None => output::emit(&links),
        };
    }
    let now = clove_core::util::now_unix();
    let mut first = true;
    for (name, list) in &links {
        if list.is_empty() && only.is_none() {
            continue;
        }
        if !first {
            eprintln!();
        }
        first = false;
        let best = sessions::best_title(list)
            .map(|l| format!("  {}", paint(DIM, sessions::one_line(&l.session.title, 70))))
            .unwrap_or_default();
        eprintln!("{}{best}", paint(BOLD, name));
        if list.is_empty() {
            eprintln!("  {}", paint(DIM, "no agent session linked"));
            continue;
        }
        let w = term_width().saturating_sub(48).clamp(24, 90);
        let mut t = Table::new(&["  AGENT", "LINK", "ACTIVE", "SESSION", "ID"]);
        for l in list {
            let s = &l.session;
            let glyph = sessions::source(&s.source).map_or("?", |x| x.glyph());
            let agent = if s.kind.is_some() {
                format!("  {glyph} subagent")
            } else {
                format!("  {glyph} {}", s.source)
            };
            let active = match &s.live {
                Some(lv) => styled(GREEN, format!("● {}", lv.status.as_deref().unwrap_or("live"))),
                None => styled(DIM, clove_core::util::human_age(now.saturating_sub(s.last_at))),
            };
            let mut title = s.title.clone();
            if let Some(p) = &s.parent_title {
                title = format!("{title} ← {p}");
            }
            t.row(vec![
                cell(agent),
                match l.strength {
                    sessions::Strength::Made | sessions::Strength::Strong => {
                        styled(GREEN, l.strength.label())
                    }
                    sessions::Strength::Medium => styled(CYAN, l.strength.label()),
                    sessions::Strength::Weak => styled(DIM, l.strength.label()),
                },
                active,
                cell(sessions::one_line(&title, w)),
                styled(DIM, short_id(&s.id)),
            ]);
        }
        t.print();
    }
    if first {
        eprintln!("{}", paint(DIM, "no agent session linked to any clone"));
    } else {
        eprintln!(
            "\n{}",
            paint(
                DIM,
                "clove sessions show <id> reads one; clove sessions resume <id> rejoins it"
            )
        );
    }
    Ok(())
}

/// The first 8 characters of an id (`agent-` kept for subagents).
fn short_id(id: &str) -> String {
    let (pre, rest) = id.strip_prefix("agent-").map_or(("", id), |r| ("agent-", r));
    format!("{pre}{}", rest.chars().take(8).collect::<String>())
}

fn show(ctx: &Ctx, id: &str, last: Option<usize>, full: bool) -> Result<()> {
    use clove_core::sessions::conv::{Item, Transcript};
    let (_, s, _) = sessions::lookup(id)?;
    let t = Transcript::open(&s)?;
    let total = t.len();
    let tail = last.map(|n| t.last_items(n)).transpose()?;
    if ctx.json {
        return match tail {
            Some(p) => output::emit(&p),
            None => output::emit(&t.range(0, total)?),
        };
    }
    let when = |at: u64| clove_core::util::human_age(clove_core::util::now_unix().saturating_sub(at));
    let label = sessions::source(&s.source).map_or("agent", |x| x.label());
    eprintln!(
        "{}  {}",
        paint(BOLD, &s.title),
        paint(DIM, format!("{label} · {}", s.id))
    );
    if let Some(p) = &s.parent_title {
        eprintln!("{}", paint(DIM, format!("subagent of {p}")));
    }
    if let Some(cwd) = &s.cwd {
        eprintln!("{}", paint(DIM, tilde(cwd)));
    }
    let clip = |t: &str, n: usize| -> String {
        if full {
            return t.to_string();
        }
        let lines: Vec<&str> = t.lines().collect();
        if lines.len() <= n {
            return t.to_string();
        }
        format!("{}\n… {} more lines", lines[..n].join("\n"), lines.len() - n)
    };
    let indent = |t: &str, pre: &str| {
        t.lines()
            .map(|l| format!("{pre}{l}"))
            .collect::<Vec<_>>()
            .join("\n")
    };
    let print = |it: Item| match it {
        Item::User { text, at } => {
            println!("\n{} {}", paint(MAGENTA.bold(), "› you"), paint(DIM, when(at)));
            println!("{}", indent(&text, "  "));
        }
        Item::Assistant { text, .. } => {
            println!("\n{}", paint(CYAN.bold(), label));
            println!("{}", indent(&text, "  "));
        }
        Item::Thinking { text, .. } => {
            if full {
                println!("{}", paint(DIM, indent(&text, "  ∴ ")));
            } else {
                println!("  {}", paint(DIM, format!("∴ thinking ({} chars)", text.len())));
            }
        }
        Item::Tool {
            name,
            input,
            result,
            result_lines,
            error,
            agent,
            ..
        } => {
            println!("  {} {}", paint(BOLD, format!("⏺ {name}")), paint(DIM, &input));
            if let Some(a) = agent {
                println!("    {}", paint(DIM, format!("subagent: clove sessions show {a}")));
            }
            if let Some(r) = result {
                let style = if error { RED } else { DIM };
                let body = clip(r.trim(), if full { usize::MAX } else { 3 });
                let n = if result_lines > 3 && full {
                    format!(" ({result_lines} lines)")
                } else {
                    String::new()
                };
                println!("{}{}", paint(style, indent(&body, "    ⎿ ")), paint(DIM, n));
            }
        }
        Item::Note { text, .. } => println!("  {}", paint(DIM, format!("· {text}"))),
    };
    if let Some(p) = tail {
        p.items.into_iter().for_each(print);
        return Ok(());
    }
    // Pages keep memory flat on a huge log.
    let mut at = 0;
    while at < total {
        let page = t.range(at, (at + 500).min(total))?;
        at = page.end;
        page.items.into_iter().for_each(print);
    }
    Ok(())
}

fn resume(ctx: &Ctx, id: &str, dry_run: bool) -> Result<()> {
    let (idx, s, f) = sessions::lookup(id)?;
    let plan = sessions::resume_plan(&idx, &s, &f)?;
    if ctx.json {
        return output::emit(&output::SessionResume {
            session: &s,
            resume: &plan,
            command: plan.shell(),
        });
    }
    if dry_run {
        println!("{}", plan.shell());
        return Ok(());
    }
    if let Some(lv) = sessions::running(&s.source, &plan) {
        bail!(
            "session {} still runs (pid {}{}); switch to its terminal instead of starting a second copy",
            plan.session,
            lv.pid,
            lv.status.as_deref().map(|x| format!(", {x}")).unwrap_or_default()
        );
    }
    plan.ready()?;
    eprintln!("{} {}", paint(GREEN, "→"), paint(DIM, plan.shell()));
    let mut cmd = plan.command();
    // Under `cd "$(clove ...)"` stdout is a pipe: the agent needs the terminal.
    if !std::io::stdout().is_terminal()
        && let Ok(tty) = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open("/dev/tty")
    {
        cmd.stdin(tty.try_clone()?).stdout(tty.try_clone()?).stderr(tty);
    }
    let status = cmd
        .status()
        .with_context(|| format!("run {} (is it on PATH?)", plan.program))?;
    if !status.success() {
        bail!("{} exited with {status}", plan.program);
    }
    Ok(())
}
