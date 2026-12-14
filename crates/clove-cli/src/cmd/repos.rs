use crate::args::{ReposAction, ReposArgs};
use crate::ctx::Ctx;
use crate::output;
use crate::render::*;
use anstream::eprintln;
use anyhow::{Result, bail};
use clove_core::Clove;

pub fn repos(ctx: &Ctx, a: &ReposArgs) -> Result<()> {
    if let Some(ReposAction::Move { repo, position }) = &a.action {
        let root = find_repo(repo)?;
        clove_core::repo_order::move_to(&root, *position as usize - 1)?;
        return managed(ctx);
    }
    if a.candidates {
        candidates(ctx)
    } else {
        managed(ctx)
    }
}

fn managed(ctx: &Ctx) -> Result<()> {
    let repos: Vec<(clove_core::RepoRecord, Option<clove_core::RepoSummary>)> = clove_core::known_repos()
        .into_iter()
        .map(|r| {
            let s = Clove::open(&r.root).ok().map(|c| c.summary());
            (r, s)
        })
        .collect();
    if ctx.json {
        let out: Vec<_> = repos
            .iter()
            .map(|(r, s)| output::Repo {
                name: &r.name,
                root: &r.root,
                summary: s.as_ref(),
            })
            .collect();
        return output::emit(&out);
    }
    if repos.is_empty() {
        eprintln!("no repos yet. {} in one", paint(BOLD, "clove init"));
        return Ok(());
    }
    let here = Clove::discover(&std::env::current_dir().unwrap_or_default())
        .ok()
        .map(|c| c.root);
    let mut t = Table::new(&["", "REPO", "CLONES", "GOLDEN", "MERGED", "PATH"]);
    for (r, s) in &repos {
        let dot = if here.as_ref() == Some(&r.root) {
            styled(CYAN, "@")
        } else {
            styled(DIM, " ")
        };
        let (clones, golden, merged) = match s {
            None => (styled(DIM, "-"), styled(RED, "can't open"), styled(DIM, "-")),
            Some(s) => (
                cell(format!("{} ({} mounted)", s.clones, s.mounted)),
                match (s.generation, s.refreshing, s.stale) {
                    (None, _, _) => styled(YELLOW, "not built"),
                    (Some(g), true, _) => styled(CYAN, format!("gen {g} · refreshing")),
                    (Some(g), _, true) => styled(YELLOW, format!("gen {g} · stale")),
                    (Some(g), _, _) => styled(GREEN, format!("gen {g} · fresh")),
                },
                if s.prunable > 0 {
                    styled(GREEN, s.prunable.to_string())
                } else {
                    styled(DIM, "-")
                },
            ),
        };
        t.row(vec![
            dot,
            styled(BOLD, r.name.clone()),
            clones,
            golden,
            merged,
            styled(DIM, tilde(&r.root)),
        ]);
    }
    t.print();
    Ok(())
}

/// A managed repo by name, or by a path in it.
fn find_repo(q: &str) -> Result<std::path::PathBuf> {
    let known = clove_core::known_repos();
    let by_name: Vec<_> = known.iter().filter(|r| r.name == q).collect();
    match by_name.as_slice() {
        [r] => return Ok(r.root.clone()),
        [] => {}
        _ => bail!("several repos are named {q}: give its path"),
    }
    if let Ok(c) = Clove::discover(std::path::Path::new(q)) {
        return Ok(c.root);
    }
    let names: Vec<_> = known.iter().map(|r| r.name.as_str()).collect();
    bail!("no repo named {q}; clove manages: {}", names.join(", "))
}

fn candidates(ctx: &Ctx) -> Result<()> {
    let found = clove_core::candidates::find();
    if ctx.json {
        return output::emit(&found);
    }
    if found.is_empty() {
        let roots: Vec<String> = clove_core::candidates::default_roots()
            .iter()
            .map(|r| tilde(r))
            .collect();
        eprintln!(
            "no unmanaged git repos found in {}. {} sets one up",
            if roots.is_empty() {
                "the usual folders".to_string()
            } else {
                roots.join(", ")
            },
            paint(BOLD, "clove init -C <dir>")
        );
        return Ok(());
    }
    let now = clove_core::util::now_unix();
    let mut t = Table::new(&["REPO", "BRANCH", "ACTIVE", "PATH"]);
    for c in &found {
        t.row(vec![
            styled(BOLD, c.name.clone()),
            match &c.branch {
                Some(b) => styled(MAGENTA, b.clone()),
                None => styled(DIM, "(detached)"),
            },
            cell(clove_core::util::human_age(now.saturating_sub(c.active))),
            styled(DIM, tilde(&c.root)),
        ]);
    }
    t.print();
    eprintln!("\n{} sets one up", paint(BOLD, "clove init -C <path>"));
    Ok(())
}
