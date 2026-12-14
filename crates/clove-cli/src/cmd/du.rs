use crate::args::DuArgs;
use crate::ctx::Ctx;
use crate::output;
use crate::render::*;
use anstream::println;
use anyhow::Result;
use clove_core::usage::{AllUsage, Inside, RepoUsage, Split, UsageItem, UsageKind};
use clove_core::util::human_bytes;

const BAR: usize = 20;

pub fn du(ctx: &Ctx, a: &DuArgs) -> Result<()> {
    if let Some(what) = &a.inside {
        let v = ctx.repo()?.disk_usage_inside(what)?;
        if ctx.json {
            return output::emit(&v);
        }
        inside(&v);
        return Ok(());
    }
    if a.all_repos {
        let repos: Vec<RepoUsage> = ctx.targets(true)?.iter().map(|c| c.measure_usage()).collect();
        let all = AllUsage::of(repos);
        if ctx.json {
            return output::emit(&all);
        }
        all_repos(&all);
        return Ok(());
    }
    let u = ctx.repo()?.measure_usage();
    if ctx.json {
        return output::emit(&u);
    }
    repo(&u);
    Ok(())
}

fn bar(part: u64, whole: u64) -> (String, usize) {
    let n = if whole == 0 {
        0
    } else {
        ((part as f64 / whole as f64) * BAR as f64).round() as usize
    };
    let s = if n == 0 && part > 0 {
        format!("▏{}", "·".repeat(BAR - 1))
    } else {
        format!("{}{}", "█".repeat(n), "·".repeat(BAR - n.min(BAR)))
    };
    (paint(CYAN, s), BAR)
}

fn label(i: &UsageItem) -> &'static str {
    match i.kind {
        UsageKind::Golden => "golden",
        UsageKind::Clone => "clone",
        UsageKind::Spare => "spare",
        UsageKind::Trash => "trash",
        UsageKind::Shared => "shared",
        UsageKind::OldGolden => "old golden",
        UsageKind::Leftover => "leftover",
        UsageKind::Slack => "image slack",
        UsageKind::State => "state",
        UsageKind::Logs => "logs",
    }
}

fn repo(u: &RepoUsage) {
    let mut head = format!(
        "{}  {} on disk",
        paint(BOLD, &u.repo),
        paint(BOLD, human_bytes(u.total_bytes))
    );
    if u.naive_bytes > u.total_bytes {
        head.push_str(&paint(
            DIM,
            format!(
                "  (its files add up to {}: {} is shared, counted once here)",
                human_bytes(u.naive_bytes),
                human_bytes(u.naive_bytes - u.total_bytes)
            ),
        ));
    }
    println!("{head}");
    if u.items.is_empty() {
        println!("{}", paint(DIM, "no golden image yet: clove init"));
        return;
    }
    let known = u.split != Split::Unknown;
    let mut t = Table::new(&[
        "",
        "KIND",
        "ON DISK",
        "",
        "SHARES WITH GOLDEN",
        "FREED IF REMOVED",
    ]);
    for i in &u.items {
        t.row(vec![
            styled(BOLD, i.name.clone()),
            styled(DIM, label(i)),
            cell(human_bytes(i.bytes)),
            bar(i.bytes, u.total_bytes),
            cell(if i.shared_with_golden > 0 {
                human_bytes(i.shared_with_golden)
            } else {
                String::new()
            }),
            match i.freed_bytes {
                Some(b) if known && i.kind == UsageKind::Golden => {
                    styled(DIM, format!("{} by a refresh", human_bytes(b)))
                }
                Some(b) if known => styled(GREEN, human_bytes(b)),
                _ => styled(DIM, "-"),
            },
        ]);
        for c in &i.checkpoints {
            t.row(vec![
                styled(DIM, format!("  checkpoint {}", c.id)),
                cell(""),
                cell(""),
                cell(""),
                cell(""),
                styled(GREEN, human_bytes(c.own_bytes)),
            ]);
        }
    }
    t.print();
    if u.split != Split::Exact {
        println!("{} {}", paint(YELLOW, "!"), u.method);
    } else {
        println!("{}", paint(DIM, format!("measured from {}", u.method)));
    }
    if u.item(UsageKind::Clone).is_some() {
        println!(
            "{}",
            paint(
                DIM,
                "clove rm moves a clone to the trash: its bytes come back when the entry goes (clove trash empty)"
            )
        );
    }
}

fn all_repos(all: &AllUsage) {
    let mut t = Table::new(&["REPO", "ON DISK", "", "FILES ADD UP TO", "CLONES", "TRASH"]);
    for u in &all.repos {
        let count = |k| u.items.iter().filter(|i| i.kind == k).count();
        let trash: u64 = u
            .items
            .iter()
            .filter(|i| i.kind == UsageKind::Trash)
            .map(|i| i.bytes)
            .sum();
        t.row(vec![
            styled(BOLD, u.repo.clone()),
            cell(human_bytes(u.total_bytes)),
            bar(u.total_bytes, all.total_bytes),
            styled(DIM, human_bytes(u.naive_bytes)),
            cell(count(UsageKind::Clone).to_string()),
            cell(if trash > 0 {
                human_bytes(trash)
            } else {
                String::new()
            }),
        ]);
    }
    t.row(vec![
        styled(DIM, "~/.clove (caches, sessions)"),
        cell(human_bytes(all.home_bytes)),
        bar(all.home_bytes, all.total_bytes),
    ]);
    t.print();
    let mut line = format!("{} in all", paint(BOLD, human_bytes(all.total_bytes)));
    if let (Some(free), Some(size)) = (all.disk_free, all.disk_total) {
        line.push_str(&format!(
            ", on a {} disk with {} free",
            human_bytes(size),
            human_bytes(free)
        ));
    }
    println!("\n{line}");
    if all.repos.iter().any(|u| u.split != Split::Exact) {
        println!(
            "{} some splits are estimates or unknown: clove du in the repo says why",
            paint(YELLOW, "!")
        );
    }
}

fn inside(v: &Inside) {
    let mut head = format!(
        "{}  {} in {} files",
        tilde(&v.path),
        paint(BOLD, human_bytes(v.bytes)),
        v.files
    );
    if let Some(used) = v.volume_used {
        head.push_str(&paint(DIM, format!("  (its volume uses {})", human_bytes(used))));
    }
    println!("{head}");
    if let Some(n) = &v.note {
        println!("{}", paint(DIM, n));
    }
    let mut t = Table::new(&["BY KIND", "", ""]);
    for k in &v.kinds {
        t.row(vec![
            cell(k.name.clone()),
            cell(human_bytes(k.bytes)),
            bar(k.bytes, v.bytes),
        ]);
    }
    t.print();
    println!();
    let mut t = Table::new(&["BY FOLDER", "", "", "FILES"]);
    for e in v.entries.iter().take(15) {
        t.row(vec![
            styled(BOLD, e.name.clone()),
            cell(human_bytes(e.bytes)),
            bar(e.bytes, v.bytes),
            styled(DIM, e.files.to_string()),
        ]);
    }
    let rest: u64 = v.entries.iter().skip(15).map(|e| e.bytes).sum();
    if v.entries.len() > 15 {
        t.row(vec![
            styled(DIM, format!("{} more", v.entries.len() - 15)),
            cell(human_bytes(rest)),
        ]);
    }
    t.print();
}
