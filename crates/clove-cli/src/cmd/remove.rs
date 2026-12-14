use crate::args::RemoveArgs;
use crate::ctx::Ctx;
use crate::output;
use crate::render::*;
use crate::shell;
use anstream::eprintln;
use anyhow::{Result, bail};
use clove_core::{Clove, Event, RemoveOptions, Reporter, Teardown};

pub fn remove(ctx: &Ctx, a: &RemoveArgs) -> Result<()> {
    let c = ctx.repo()?;
    let warnings = std::sync::Mutex::new(vec![]);
    let forward = |e: Event| {
        if let Event::Warn { message } = &e {
            warnings.lock().unwrap().push(message.clone());
        }
        ctx.reporter().event(e);
    };
    let r: &dyn Reporter = &forward;
    let teardown = if a.no_teardown {
        Teardown::Skip
    } else if a.strict_teardown {
        Teardown::Strict
    } else {
        Teardown::Run
    };
    // Clones first; what isn't one may be a plain git worktree.
    let mut plain = vec![];
    let names = if a.all {
        c.clone_names()?
    } else {
        let mut names = vec![];
        for q in &a.clones {
            match c.resolve(q) {
                Ok(n) => names.push(n),
                Err(e) => match c.resolve_worktree(q) {
                    Ok(w) => plain.push(w),
                    Err(_) => return Err(e),
                },
            }
        }
        names
    };
    let names = with_forks_decided(ctx, &c, names, a)?;
    let mut removed_worktrees = vec![];
    for w in &plain {
        if !ctx.json {
            eprintln!(
                "{} {} {}",
                paint(MAGENTA, "−"),
                paint(BOLD, &w.name),
                paint(DIM, "(plain git worktree: git worktree remove)")
            );
        }
        let opts = RemoveOptions {
            force: a.force,
            delete_branch: !a.keep_branch,
            branch_merged: false,
            unlock: a.unlock,
            ..Default::default()
        };
        if !ctx.json && w.locked && a.unlock {
            let why = w.lock_reason.as_deref().unwrap_or("no reason given");
            eprintln!("  {}", paint(DIM, format!("unlocking (locked: {why})")));
        }
        if !ctx.json && w.dirty == Some(true) && !w.changes.is_empty() {
            let verb = if a.force { "discarding" } else { "uncommitted" };
            eprintln!("  {}", paint(DIM, format!("{verb}:")));
            for l in &w.changes {
                eprintln!("    {}", paint(DIM, l));
            }
            if w.changes_total > w.changes.len() {
                eprintln!(
                    "    {}",
                    paint(DIM, format!("and {} more", w.changes_total - w.changes.len()))
                );
            }
        }
        c.remove_worktree(&w.path, &opts, r)?;
        if std::env::current_dir().is_ok_and(|d| d.starts_with(&w.path)) {
            shell::request_cd(&c.root);
        }
        removed_worktrees.push(w.path.clone());
    }
    // The shell's cwd keeps a volume busy. With shell integration, the
    // wrapper cds to the main checkout and then removes that clone.
    let cwd = std::env::current_dir().ok();
    let inside = |n: &String| cwd.as_ref().is_some_and(|d| d.starts_with(c.mount_of(n)));
    let mut removed = vec![];
    let mut when_free = std::collections::BTreeMap::new();
    for n in &names {
        if inside(n) && !a.force {
            let mut args = vec!["rm".to_string()];
            if a.keep_branch {
                args.push("--keep-branch".into());
            }
            if a.no_teardown {
                args.push("--no-teardown".into());
            }
            if a.strict_teardown {
                args.push("--strict-teardown".into());
            }
            if a.purge {
                args.push("--purge".into());
            }
            // Its forks were decided above (gone already, or staying).
            args.push("--keep-forks".into());
            args.push(n.clone());
            if shell::request_cd_then(&c.root, &args) {
                eprintln!(
                    "{} {} {}",
                    paint(MAGENTA, "−"),
                    paint(BOLD, n),
                    paint(DIM, "(after leaving it)")
                );
                continue;
            }
            // No shell integration (an agent, a script): the clone
            // is busy, so it goes once whatever runs in it exits.
        }
        if !ctx.json {
            eprintln!("{} {}", paint(MAGENTA, "−"), paint(BOLD, n));
        }
        let opts = RemoveOptions {
            force: a.force,
            delete_branch: !a.keep_branch,
            branch_merged: false,
            unlock: false,
            teardown,
            purge: a.purge,
            ..Default::default()
        };
        match c.remove_or_defer(n, &opts, r)? {
            clove_core::Removal::Removed => {
                if inside(n) {
                    shell::request_cd(&c.root);
                }
                removed.push(n.clone());
            }
            clove_core::Removal::WhenFree(users) => {
                if !ctx.json {
                    let holders = c.holders(n);
                    let one = holders.len().max(users.len()) == 1;
                    let who = if holders.is_empty() {
                        format!("in use by {}", users.join(", "))
                    } else {
                        clove_core::busy_reason(&holders)
                    };
                    eprintln!(
                        "  {} {who}: removing it as soon as {} exit{} (--force to pull it now)",
                        paint(CYAN, "↻"),
                        if one { "it" } else { "they" },
                        if one { "s" } else { "" },
                    );
                    eprintln!(
                        "    {}",
                        paint(DIM, format!("clove ps {n}: where they run; --stop ends them"))
                    );
                }
                when_free.insert(n.clone(), users);
            }
        }
    }
    if !when_free.is_empty() {
        c.spawn_pending_waiter();
    }
    let trashed: Vec<String> = removed
        .iter()
        .filter(|n| {
            c.last_removal(n)
                .and_then(|e| e.trash)
                .is_some_and(|id| c.in_trash(&id))
        })
        .cloned()
        .collect();
    if !ctx.json && !trashed.is_empty() {
        let keep = clove_core::util::human_age(c.config.trash.keep_secs);
        let first = &trashed[0];
        eprintln!(
            "  {}",
            paint(
                DIM,
                format!("in the trash for {keep}: `clove restore {first}` brings it back as it was")
            )
        );
    }
    if ctx.json {
        return output::emit(&output::RemoveOut {
            removed,
            when_free,
            trashed,
            removed_worktrees,
            warnings: warnings.into_inner().unwrap(),
        });
    }
    Ok(())
}

/// Clones to remove once forks are decided: a named clone with forks takes
/// them along (--with-forks, or yes at the prompt), leaves them
/// (--keep-forks), or stops the command. Forks go before their parent,
/// deepest first.
fn with_forks_decided(ctx: &Ctx, c: &Clove, names: Vec<String>, a: &RemoveArgs) -> Result<Vec<String>> {
    let all = c.list(false)?;
    clove_core::lineage::removal_order(&all, &names, |n, extra| {
        let one = extra.len() == 1;
        let them = if one { "it" } else { "them" };
        if a.with_forks {
            Ok(true)
        } else if a.keep_forks {
            Ok(false)
        } else if ctx.interactive() {
            ask(
                &format!(
                    "{n} has {} fork{}. Remove {them} too?",
                    extra.len(),
                    plural(extra.len())
                ),
                extra,
                true,
            )
            .map_err(Into::into)
        } else {
            bail!(
                "`{n}` has fork{}: {}. Pass --with-forks to remove {them} too, or --keep-forks to keep {them}",
                plural(extra.len()),
                extra.join(", "),
            );
        }
    })
}
