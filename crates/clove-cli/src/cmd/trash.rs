use crate::args::{RestoreArgs, TrashArgs, TrashCmd};
use crate::ctx::Ctx;
use crate::output;
use crate::render::*;
use anstream::eprintln;
use anyhow::Result;
use clove_core::history::ago;
use clove_core::util::{human_age, human_bytes, now_unix};

pub fn restore(ctx: &Ctx, a: &RestoreArgs) -> Result<()> {
    let c = ctx.repo()?;
    let done = c.restore(&a.clone, a.as_name.as_deref(), ctx.reporter())?;
    if ctx.json {
        return output::emit(&done);
    }
    let mut line = format!(
        "{} {} {}",
        paint(GREEN, "●"),
        paint(BOLD, &done.clone.name),
        tilde(&done.clone.path)
    );
    if done.from != done.clone.name {
        line.push_str(&format!(" {}", paint(DIM, format!("(was {})", done.from))));
    }
    eprintln!("{line}");
    if done.branch_created
        && let Some(b) = &done.clone.branch
    {
        eprintln!("  {}", paint(DIM, format!("branch {b} recreated")));
    }
    Ok(())
}

pub fn trash(ctx: &Ctx, a: &TrashArgs) -> Result<()> {
    let c = ctx.repo()?;
    match &a.action {
        None => list(ctx, &c),
        Some(TrashCmd::Empty { entries, older_than }) => {
            let older = older_than
                .as_deref()
                .map(clove_core::config::parse_duration)
                .transpose()?;
            if entries.is_empty() && ctx.interactive() {
                let now = now_unix();
                let due: Vec<_> = c
                    .trash()
                    .into_iter()
                    .filter(|t| older.is_none_or(|o| now.saturating_sub(t.entry.at) >= o))
                    .collect();
                if due.is_empty() {
                    eprintln!("nothing to delete");
                    return Ok(());
                }
                let bytes: u64 = due.iter().map(|t| t.bytes).sum();
                let q = format!(
                    "Delete {} removed clone{} ({}) for good?",
                    due.len(),
                    plural(due.len()),
                    human_bytes(bytes)
                );
                let names: Vec<String> = due.iter().map(|t| t.entry.name.clone()).collect();
                if !ask(&q, &[names.join(", ")], false)? {
                    return Ok(());
                }
            }
            let gone = if entries.is_empty() {
                c.empty_trash(older)?
            } else {
                c.purge_trash(entries)?
            };
            if ctx.json {
                return output::emit(&gone);
            }
            if gone.is_empty() {
                eprintln!("nothing to delete");
            }
            for t in &gone {
                eprintln!(
                    "{} {} {}",
                    paint(MAGENTA, "−"),
                    paint(BOLD, &t.entry.name),
                    paint(DIM, format!("({} freed)", human_bytes(t.bytes)))
                );
            }
            Ok(())
        }
    }
}

fn list(ctx: &Ctx, c: &clove_core::Clove) -> Result<()> {
    let items = c.trash();
    let sum = c.trash_summary();
    if ctx.json {
        return output::emit(&output::TrashOut {
            entries: &items,
            bytes: sum.bytes,
            keep_secs: sum.keep_secs,
            disk_low: sum.disk_low,
            min_free_bytes: sum.min_free_bytes,
        });
    }
    if sum.keep_secs == 0 {
        eprintln!(
            "{}",
            paint(DIM, "the trash is off (trash.keep = 0): removals delete at once")
        );
    }
    if items.is_empty() {
        eprintln!("the trash is empty");
        return Ok(());
    }
    let now = now_unix();
    let mut t = Table::new(&["NAME", "REMOVED", "HOW", "BRANCH", "HOLDS", "GOES IN"]);
    for i in &items {
        let e = &i.entry;
        let left = i.expires_at.saturating_sub(now);
        t.row(vec![
            styled(BOLD, e.name.clone()),
            styled(DIM, ago(now.saturating_sub(e.at))),
            cell(e.by.label()),
            styled(MAGENTA, e.branch.clone().unwrap_or_else(|| "(detached)".into())),
            cell(match i.checkpoints {
                0 => human_bytes(i.bytes),
                1 => format!("{} (1 checkpoint)", human_bytes(i.bytes)),
                n => format!("{} ({n} checkpoints)", human_bytes(i.bytes)),
            }),
            styled(
                DIM,
                if left == 0 {
                    "next gc".into()
                } else {
                    human_age(left)
                },
            ),
        ]);
    }
    t.print();
    eprintln!(
        "\n{} held. {} brings one back; {} deletes them.",
        human_bytes(sum.bytes),
        paint(BOLD, "clove restore <name>"),
        paint(BOLD, "clove trash empty")
    );
    if sum.disk_low {
        eprintln!(
            "{} the disk is low: the oldest entries go first",
            paint(YELLOW, "!")
        );
    }
    Ok(())
}
