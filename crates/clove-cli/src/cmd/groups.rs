use crate::args::GroupArgs;
use crate::ctx::Ctx;
use crate::output;
use crate::render::*;
use anstream::{eprintln, println};
use anyhow::{Result, bail};
use clove_core::groups::{Group, GroupSuggestion};
use serde::Serialize;

#[derive(Serialize)]
struct Filed<'a> {
    group: Option<&'a str>,
    clones: Vec<String>,
}

/// One clone's group, and the one suggested for it.
#[derive(Serialize)]
struct Shown {
    clone: String,
    group: Option<String>,
    suggested: Option<GroupSuggestion>,
}

pub fn group(ctx: &Ctx, a: &GroupArgs) -> Result<()> {
    let c = ctx.repo()?;
    if let Some(v) = &a.rename {
        let g = c.rename_group(&v[0], &v[1])?;
        return done(ctx, &g, &format!("{} → {}", v[0], paint(BOLD, &g.name)));
    }
    if let Some(v) = &a.color {
        let g = c.set_group_color(&v[0], &v[1])?;
        return done(ctx, &g, &format!("{} is {}", paint(BOLD, &g.name), g.color));
    }
    if let Some(name) = &a.ungroup {
        let clones = c.ungroup(name)?;
        if ctx.json {
            return output::emit(&Filed { group: None, clones });
        }
        eprintln!(
            "{} {name} is gone; {} ungrouped",
            paint(GREEN, "●"),
            clones.join(", ")
        );
        return Ok(());
    }
    if a.clear {
        let (targets, left) = targets(&c, &a.names, a.with_forks, None)?;
        let clones = c.set_group(&targets, None)?;
        if ctx.json {
            return output::emit(&Filed { group: None, clones });
        }
        eprintln!("{} {} ungrouped", paint(GREEN, "●"), clones.join(", "));
        forks_hint(&left);
        return Ok(());
    }
    let [clones @ .., group] = a.names.as_slice() else {
        bail!("name the clones, then the group");
    };
    if clones.is_empty() {
        return show(ctx, group);
    }
    let (targets, left) = targets(&c, clones, a.with_forks, Some(group.trim()))?;
    let clones = c.set_group(&targets, Some(group))?;
    let g = c.group(group.trim())?;
    if ctx.json {
        return output::emit(&Filed {
            group: Some(&g.name),
            clones,
        });
    }
    eprintln!(
        "{} {} → {}",
        paint(group_style(&g.color), "●"),
        clones.join(", "),
        paint(BOLD, &g.name)
    );
    forks_hint(&left);
    Ok(())
}

/// The clones to change, their forks too with `--with-forks`; and the forks
/// left out that aren't in the target group already, for the hint.
fn targets(
    c: &clove_core::Clove,
    queries: &[String],
    with_forks: bool,
    group: Option<&str>,
) -> Result<(Vec<String>, Vec<String>)> {
    let names = queries.iter().map(|q| c.resolve(q)).collect::<Result<Vec<_>>>()?;
    let forks = c.forks_of_clones(&names)?;
    if with_forks {
        return Ok(([names, forks].concat(), vec![]));
    }
    let left = forks
        .into_iter()
        .filter(|f| c.clone_meta(f).ok().flatten().and_then(|m| m.group).as_deref() != group)
        .collect();
    Ok((names, left))
}

fn forks_hint(left: &[String]) {
    if left.is_empty() {
        return;
    }
    let n = left.len();
    eprintln!(
        "  {}",
        paint(
            DIM,
            format!(
                "{n} fork{} stay{} in {} group: {}; --with-forks moves them too",
                plural(n),
                if n == 1 { "s" } else { "" },
                if n == 1 { "its" } else { "their" },
                left.join(", ")
            )
        )
    );
}

fn done(ctx: &Ctx, g: &Group, line: &str) -> Result<()> {
    if ctx.json {
        return output::emit(g);
    }
    eprintln!("{} {line}", paint(group_style(&g.color), "●"));
    Ok(())
}

/// `clove group <clone>`: its group, or what to file it under.
fn show(ctx: &Ctx, query: &str) -> Result<()> {
    let c = ctx.repo()?;
    let name = c.resolve(query)?;
    let group = c.clone_meta(&name)?.and_then(|m| m.group);
    let suggested = c
        .clone_groups()?
        .suggestions
        .into_iter()
        .find(|s| s.clones.contains(&name));
    if ctx.json {
        return output::emit(&Shown {
            clone: name,
            group,
            suggested,
        });
    }
    match (&group, &suggested) {
        (Some(g), _) => println!("{g}"),
        (None, Some(s)) => {
            eprintln!("{name} is in no group; suggested: {}", paint(BOLD, &s.name));
            eprintln!("  {}", paint(DIM, file_command(s)));
        }
        (None, None) => eprintln!(
            "{name} is in no group; {}",
            paint(DIM, format!("clove group {name} <group>"))
        ),
    }
    Ok(())
}

fn file_command(s: &GroupSuggestion) -> String {
    let name = if s.name.contains(' ') {
        format!("'{}'", s.name)
    } else {
        s.name.clone()
    };
    format!("clove group {} {name}", s.clones.join(" "))
}

pub fn groups(ctx: &Ctx) -> Result<()> {
    let c = ctx.repo()?;
    let all = c.clone_groups()?;
    if ctx.json {
        return output::emit(&all);
    }
    if all.groups.is_empty() && all.suggestions.is_empty() {
        eprintln!("no groups yet. {}", paint(BOLD, "clove group <clone>... <group>"));
        return Ok(());
    }
    let mut t = Table::new(&["", "GROUP", "CLONES", ""]);
    for g in &all.groups {
        t.row(vec![
            styled(group_style(&g.color), "●"),
            styled(BOLD, g.name.clone()),
            cell(g.clones.len().to_string()),
            styled(DIM, g.clones.join(", ")),
        ]);
    }
    if !all.groups.is_empty() {
        t.print();
    }
    if !all.suggestions.is_empty() {
        if !all.groups.is_empty() {
            eprintln!();
        }
        eprintln!("{}", paint(DIM, "suggested, from branch names:"));
        for s in &all.suggestions {
            let what = if s.existing { "add to" } else { "group as" };
            eprintln!(
                "  {what} {} {}",
                paint(BOLD, &s.name),
                paint(DIM, format!("({})", s.clones.join(", ")))
            );
            eprintln!("    {}", paint(CYAN, file_command(s)));
        }
    }
    Ok(())
}
