//! `suggest`: steps the golden image could run, learned from what agents ran
//! by hand in this repo's clones. Read only, unless --apply.

use crate::args::SuggestArgs;
use crate::ctx::Ctx;
use crate::output;
use crate::render::*;
use anstream::eprintln;
use anyhow::{Context, Result, bail};
use clove_core::Clove;
use clove_core::suggest::{Confidence, Report, Scope, Suggestion};

pub fn suggest(ctx: &Ctx, a: &SuggestArgs) -> Result<()> {
    let c = match &a.repo {
        Some(name) => {
            let r = clove_core::known_repos()
                .into_iter()
                .find(|r| &r.name == name)
                .with_context(|| format!("clove manages no repo named {name} (clove repos lists them)"))?;
            Clove::open(&r.root)?
        }
        None => ctx.repo()?,
    };
    let report = c.suggestions()?;
    if let Some(name) = &a.apply {
        return apply(ctx, &c, &report, name, a.yes);
    }
    if ctx.json {
        return output::emit(&report);
    }
    print(&c, &report);
    Ok(())
}

fn apply(ctx: &Ctx, c: &Clove, report: &Report, name: &str, yes: bool) -> Result<()> {
    let s = report
        .suggestions
        .iter()
        .find(|s| s.name == name)
        .with_context(|| format!("no suggestion named {name} (clove suggest lists them)"))?;
    let path = clove_core::settings::Layer::You.path(&c.root, &c.name);
    if !yes {
        if !ctx.interactive() {
            bail!("add --yes to write {} without asking", path.display());
        }
        let details: Vec<String> = s.toml.lines().map(str::to_string).collect();
        if !ask(&format!("Add {} to {}?", s.name, tilde(&path)), &details, true)? {
            eprintln!("{}", paint(DIM, "nothing written"));
            return Ok(());
        }
    }
    let path = c.apply_suggestion(s)?;
    if ctx.json {
        return output::emit(&output::Applied {
            applied: &s.name,
            path: &path,
        });
    }
    eprintln!(
        "{} added {} to {}; clove refresh runs it in the golden image",
        paint(GREEN, "✓"),
        paint(BOLD, &s.name),
        tilde(&path)
    );
    Ok(())
}

fn print(c: &Clove, r: &Report) {
    eprintln!(
        "{}",
        paint(
            DIM,
            format!(
                "{}: read {} agent session{} that ran in {} clone{}",
                r.repo,
                r.sessions,
                plural(r.sessions),
                r.clones,
                plural(r.clones)
            )
        )
    );
    if r.suggestions.is_empty() {
        eprintln!("no setup suggestions: no command agents ran by hand shows up in 2 clones or more");
    }
    for (i, s) in r.suggestions.iter().enumerate() {
        print_one(i + 1, s);
    }
    if !r.covered.is_empty() {
        eprintln!(
            "\n{}",
            paint(DIM, "Agents also ran these, which a step already runs:")
        );
        for cv in &r.covered {
            let at = if cv.dir.is_empty() {
                String::new()
            } else {
                format!(" in {}", cv.dir)
            };
            eprintln!(
                "  {}",
                paint(
                    DIM,
                    format!("{}{at} ({} clones), step {}", cv.command, cv.clones, cv.step)
                )
            );
        }
    }
    if !r.suggestions.is_empty() {
        let path = clove_core::settings::Layer::You.path(&c.root, &c.name);
        eprintln!(
            "\n{}",
            paint(
                DIM,
                format!(
                    "clove suggest --apply <name> adds one to {} (yours only); paste team ones into .clove.toml",
                    tilde(&path)
                )
            )
        );
    }
}

fn print_one(n: usize, s: &Suggestion) {
    let e = &s.evidence;
    let (conf, style) = match s.confidence {
        Confidence::High => ("high", GREEN),
        Confidence::Medium => ("medium", YELLOW),
        Confidence::Low => ("low", DIM),
    };
    let scope = match s.scope {
        Scope::Team => "team (.clove.toml)",
        Scope::You => "you (this machine's paths)",
    };
    eprintln!(
        "\n{} {}  {} {}",
        paint(BOLD, format!("{n}.")),
        paint(BOLD, &s.name),
        paint(style, conf),
        paint(DIM, format!("· fits {scope}"))
    );
    let mut why = vec![format!("{} clones", e.clones.len())];
    if e.fixes > 0 {
        why.push(format!("fixed a missing artifact in {}", e.fixes));
    }
    if e.confirmed > 0 {
        why.push(format!("the failing command passed after it in {}", e.confirmed));
    }
    if e.early > 0 {
        why.push(format!("ran before the first edit in {}", e.early));
    }
    eprintln!("   {}", paint(DIM, why.join(", ")));
    for cmd in &e.commands {
        eprintln!("   {} {}", paint(DIM, format!("ran ×{}", cmd.count)), cmd.text);
    }
    for err in &e.errors {
        eprintln!(
            "   {} {}",
            paint(DIM, format!("after ×{}", err.count)),
            paint(RED, &err.text)
        );
    }
    eprintln!("   {}", paint(DIM, format!("clones: {}", e.clones.join(", "))));
    for l in s.toml.lines() {
        eprintln!("   {}", paint(CYAN, l));
    }
}
