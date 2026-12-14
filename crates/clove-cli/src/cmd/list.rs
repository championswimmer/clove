use super::prune::maybe_background_pr_check;
use crate::args::ListArgs;
use crate::ctx::Ctx;
use crate::output;
use crate::render::*;
use anstream::eprintln;
use anyhow::Result;
use clove_core::{CloneInfo, Clove, OtherWorktree, PrState, StatusPart};

pub fn list(ctx: &Ctx, a: &ListArgs) -> Result<()> {
    let status = !a.fast;
    let c = ctx.repo()?;
    let others = c.other_worktrees(status)?;
    if a.worktrees {
        maybe_background_pr_check(&c);
        if ctx.json {
            return output::emit(&others);
        }
        if others.is_empty() {
            eprintln!("no other git worktrees");
        }
        print_worktrees(&others, status, false);
        return Ok(());
    }
    let mut clones = c.list(status)?;
    if let Some(g) = &a.group {
        let g = g.trim();
        if !clones.iter().any(|c| c.group.as_deref() == Some(g)) {
            anyhow::bail!("no group named `{g}`");
        }
        clones.retain(|c| c.group.as_deref() == Some(g));
    }
    maybe_background_pr_check(&c);
    if ctx.json {
        return output::emit(&clones);
    }
    if clones.is_empty() {
        let hint = if c.record()?.is_some() {
            "clove new <branch>"
        } else {
            "clove init"
        };
        eprintln!("no clones yet. {}", paint(BOLD, hint));
        print_worktrees(&others, status, true);
        print_recent_auto_prunes(&c);
        return Ok(());
    }
    // PRs from the last `clove prune` or background check; never asks GitHub here.
    let prs: std::collections::BTreeMap<String, clove_core::MergeCheck> = c
        .prune_cache()
        .map(|p| p.checks.into_iter().map(|m| (m.clone.clone(), m)).collect())
        .unwrap_or_default();
    let mut headers = vec!["", "NAME", "BRANCH", "CHANGES"];
    if !prs.is_empty() {
        headers.push("PR");
    }
    headers.extend(["AGE", "OWN", "PATH"]);
    let mut t = Table::new(&headers);
    let mut prunable = 0;
    let mut broken = 0;
    let now = clove_core::util::now_unix();
    let cwd = std::env::current_dir().unwrap_or_default();
    // Forks under their parent, as a tree; with no forks (or --flat), the plain list.
    let tree = |part: &[CloneInfo]| -> Vec<(CloneInfo, String)> {
        if a.flat {
            part.iter().map(|c| (c.clone(), String::new())).collect()
        } else {
            fork_tree(part).into_iter().map(|(c, s)| (c.clone(), s)).collect()
        }
    };
    // With groups, a section each (ungrouped last); forks stay in their own group.
    let sections = sections(&clones);
    let colors: std::collections::BTreeMap<String, String> = c
        .clone_groups()
        .map(|g| g.groups.into_iter().map(|g| (g.name, g.color)).collect())
        .unwrap_or_default();
    let grouped = sections.iter().any(|(g, _)| g.is_some());
    let mut order: Vec<(Option<String>, CloneInfo, String)> = vec![];
    for (g, part) in &sections {
        for (i, stem) in tree(part) {
            order.push((g.clone(), i, stem));
        }
    }
    let mut last: Option<Option<String>> = None;
    for (g, i, stem) in &order {
        let (i, stem) = (i, stem.clone());
        if grouped && last.as_ref() != Some(g) {
            let n = sections.iter().find(|(s, _)| s == g).map_or(0, |s| s.1.len());
            t.section(match g {
                Some(g) => format!(
                    "{} {} {}",
                    paint(group_style(colors.get(g).map_or("bottle", String::as_str)), "■"),
                    paint(BOLD, g),
                    paint(DIM, n.to_string())
                ),
                None => format!("{} {}", paint(DIM, "□ no group"), paint(DIM, n.to_string())),
            });
            last = Some(g.clone());
        }
        let here = cwd.starts_with(i.path.parent().unwrap_or(&i.path));
        let dot = if !i.mounted {
            styled(DIM, "○")
        } else if here {
            styled(CYAN, "@")
        } else {
            styled(GREEN, "●")
        };
        let branch = match &i.branch {
            Some(b) => styled(MAGENTA, b.clone()),
            None => styled(DIM, format!("({})", i.head.as_deref().unwrap_or("detached"))),
        };
        if i.issue.is_some() {
            broken += 1;
        }
        let state = i.state();
        let words = state
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join(" ");
        let changes = match state.first() {
            Some(StatusPart::RemovingWhenFree) => styled(CYAN, words),
            Some(StatusPart::Clean | StatusPart::Unmounted | StatusPart::Unknown) => styled(DIM, words),
            _ => styled(YELLOW, words),
        };
        let name = if stem.is_empty() {
            styled(BOLD, i.name.clone())
        } else {
            (
                format!("{}{}", paint(DIM, &stem), paint(BOLD, &i.name)),
                stem.chars().count() + i.name.chars().count(),
            )
        };
        let mut row = vec![dot, name, branch, changes];
        if !prs.is_empty() {
            let m = prs.get(&i.name);
            if m.is_some_and(|m| m.verdict == clove_core::Verdict::Prune) {
                prunable += 1;
            }
            row.push(pr_cell(m.and_then(|m| m.pr.as_ref())));
        }
        row.extend([
            cell(clove_core::util::human_age(now.saturating_sub(i.created_at))),
            cell(clove_core::util::human_bytes(i.own_bytes)),
            styled(DIM, tilde(&i.path)),
        ]);
        t.row(row);
    }
    t.print();
    print_worktrees(&others, status, true);
    if broken > 0 {
        eprintln!(
            "\n{} {broken} clone{} broken outside clove: {} finishes removing {}",
            paint(YELLOW, "!"),
            if broken == 1 { " was" } else { "s were" },
            paint(BOLD, "clove gc --apply"),
            if broken == 1 { "it" } else { "them" }
        );
    }
    if prunable > 0 {
        eprintln!(
            "\n{} {prunable} merged clone{} can go: {}",
            paint(GREEN, "✓"),
            plural(prunable),
            paint(BOLD, "clove prune")
        );
    }
    print_recent_auto_prunes(&c);
    Ok(())
}

fn pr_cell(pr: Option<&clove_core::Pr>) -> (String, usize) {
    match pr {
        Some(p) => {
            let (style, word) = match p.state {
                PrState::Merged => (GREEN, "merged"),
                PrState::Open => (CYAN, "open"),
                PrState::Closed => (DIM, "closed"),
            };
            styled(style, format!("#{} {word}", p.number))
        }
        None => styled(DIM, "-"),
    }
}

/// Clones split by group, groups by name, ungrouped last; one section of all
/// of them when none has a group.
fn sections(clones: &[CloneInfo]) -> Vec<(Option<String>, Vec<CloneInfo>)> {
    let mut by: std::collections::BTreeMap<Option<String>, Vec<CloneInfo>> = Default::default();
    for c in clones {
        by.entry(c.group.clone()).or_default().push(c.clone());
    }
    let ungrouped = by.remove(&None);
    let mut out: Vec<_> = by.into_iter().collect();
    if let Some(u) = ungrouped {
        out.push((None, u));
    }
    out
}

/// Clones in tree order, each with the connectors that draw it under its
/// parent. Roots keep their order and get no prefix, so a repo without forks
/// lists as before.
fn fork_tree(clones: &[CloneInfo]) -> Vec<(&CloneInfo, String)> {
    clove_core::Forest::new(clones)
        .rows(clones, &|_| true, &|_| true)
        .into_iter()
        .map(|r| (r.clone, r.gutter()))
        .collect()
}

/// Clones the service removed in the last day, so nobody wonders where they went.
fn print_recent_auto_prunes(c: &Clove) {
    let now = clove_core::util::now_unix();
    let recent: Vec<_> = c
        .history()
        .into_iter()
        .take_while(|e| now.saturating_sub(e.at) < 86_400)
        .filter(|e| e.by == clove_core::history::By::AutoPrune)
        .collect();
    if recent.is_empty() {
        return;
    }
    eprintln!();
    for e in &recent {
        eprintln!("{} {}", paint(YELLOW, "−"), paint(DIM, e.summary(now)));
    }
    eprintln!("{}", paint(DIM, "branches and how to get them back: clove log"));
}

/// The "other git worktrees" section: dimmer than clones, after them.
fn print_worktrees(others: &[OtherWorktree], status: bool, heading: bool) {
    if others.is_empty() {
        return;
    }
    if heading {
        eprintln!(
            "\n{} {}",
            paint(DIM, "other git worktrees"),
            paint(
                DIM,
                "(not clones: `clove adopt` makes one a clone, `clove rm` removes it)"
            )
        );
    }
    let mut t = Table::new(&["", "NAME", "BRANCH", "STATE", "PR", "PATH"]);
    for w in others {
        let branch = match &w.branch {
            Some(b) => styled(MAGENTA, b.clone()),
            None => styled(DIM, format!("({})", w.head.as_deref().unwrap_or("detached"))),
        };
        let mut state = vec![];
        if w.missing {
            state.push("missing".to_string());
        }
        if w.locked {
            state.push(match &w.lock_reason {
                Some(r) => format!("locked: {r}"),
                None => "locked".into(),
            });
        }
        if w.dirty == Some(true) {
            state.push("dirty".into());
        }
        if let Some(n) = w.detached_commits.filter(|n| *n > 0) {
            state.push(format!("{n} commit{} on no branch", plural(n as usize)));
        }
        let state = if state.is_empty() {
            styled(DIM, if status { "clean" } else { "-" })
        } else {
            styled(YELLOW, state.join(", "))
        };
        t.row(vec![
            styled(DIM, "◇"),
            cell(w.name.clone()),
            branch,
            state,
            pr_cell(w.pr.as_ref()),
            styled(DIM, tilde(&w.path)),
        ]);
    }
    t.print();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ci(name: &str, from: Option<&str>) -> CloneInfo {
        CloneInfo {
            name: name.into(),
            path: std::path::PathBuf::from(format!("/w/app.clove/{name}/app")),
            mounted: true,
            branch: Some(name.replace('-', "/")),
            head: None,
            dirty: None,
            ahead: None,
            behind: None,
            image_bytes: 0,
            own_bytes: 0,
            created_at: 0,
            golden_generation: 1,
            timings: vec![],
            total_ms: 0.0,
            failed_steps: vec![],
            issue: None,
            removing_when_free: false,
            operation: None,
            status_pending: false,
            forked_from: from.map(String::from),
            checkpoints: 0,
            port_offset: None,
            id: None,
            group: None,
            placed: false,
        }
    }

    fn tree(clones: &[CloneInfo]) -> Vec<String> {
        fork_tree(clones)
            .into_iter()
            .map(|(c, stem)| format!("{stem}{}", c.name))
            .collect()
    }

    #[test]
    fn ls_without_forks_is_the_plain_list() {
        let clones = [ci("b", None), ci("a", None), ci("c", None)];
        assert_eq!(tree(&clones), ["b", "a", "c"]);
    }

    #[test]
    fn ls_draws_forks_under_their_parent() {
        let clones = [
            ci("x", None),
            ci("x-a", Some("x")),
            ci("y", None),
            ci("x-b", Some("x")),
            ci("x-a-a", Some("x-a")),
            // Its parent is gone (removed with --keep-forks): a root again.
            ci("z-a", Some("z")),
        ];
        assert_eq!(
            tree(&clones),
            ["x", "├─ x-a", "│  └─ x-a-a", "└─ x-b", "y", "z-a"]
        );
    }
}
