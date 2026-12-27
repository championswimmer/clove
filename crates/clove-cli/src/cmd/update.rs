use crate::args::{SetupArgs, UpdateArgs};
use crate::ctx::{Ctx, Reported};
use crate::output::{self, CloneUpdate};
use crate::render::*;
use anstream::eprintln;
use anyhow::{Context, Result, bail};
use clove_core::Clove;
use clove_core::update::{Strategy, Update, UpdateOptions};

pub fn setup(ctx: &Ctx, a: &SetupArgs) -> Result<()> {
    let c = ctx.repo()?;
    let name = c.resolve(a.clone.as_deref().unwrap_or("."))?;
    if !ctx.json {
        eprintln!("{} {}", paint(BOLD, "setup"), name);
    }
    let info = c.setup_clone(&name, a.all, ctx.reporter())?;
    if ctx.json {
        return output::emit(&info);
    }
    if !info.failed_steps.is_empty() {
        bail!("setup failed: {}", info.failed_steps.join(", "));
    }
    Ok(())
}

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Run,
    Continue,
    Abort,
}

pub fn update(ctx: &Ctx, a: &UpdateArgs) -> Result<()> {
    let strategy = if a.merge {
        Some(Strategy::Merge)
    } else if a.rebase {
        Some(Strategy::Rebase)
    } else {
        None
    };
    let mode = if a.continue_ {
        Mode::Continue
    } else if a.abort {
        Mode::Abort
    } else {
        Mode::Run
    };
    let fetch = !a.no_fetch;
    let c = ctx.repo()?;
    // `--resolve` on a clone already stopped on conflicts: straight to the resolver.
    if a.resolve && mode == Mode::Run && a.clones.len() <= 1 {
        let name = c.resolve(a.clones.first().map_or(".", String::as_str))?;
        if c.info(&name, false)?.operation.is_some() {
            return run_resolver(ctx, &c, &name);
        }
    }
    let names: Vec<String> = if a.all {
        c.clone_names()?
    } else if a.clones.is_empty() {
        vec![c.resolve(".")?]
    } else {
        a.clones.iter().map(|q| c.resolve(q)).collect::<Result<_>>()?
    };
    // One fetch for all of them.
    if fetch && mode == Mode::Run && names.len() > 1 {
        c.fetch()?;
    }
    let opts = UpdateOptions {
        strategy,
        autostash: if a.autostash {
            Some(true)
        } else if a.no_autostash {
            Some(false)
        } else {
            None
        },
        fetch: fetch && names.len() == 1,
    };
    let r = ctx.reporter();
    let mut results = vec![];
    let mut trouble = false;
    for name in &names {
        if !ctx.json && names.len() > 1 {
            eprintln!("{} {}", paint(BOLD, "update"), name);
        }
        if mode == Mode::Abort {
            match c.update_abort(name) {
                Ok(()) => {
                    if !ctx.json {
                        eprintln!(
                            "{} {name}: back where it was before the update",
                            paint(GREEN, "✓")
                        );
                    }
                    results.push(CloneUpdate::Aborted {
                        clone: name.clone(),
                        aborted: true,
                    });
                }
                Err(e) => {
                    trouble = true;
                    if !ctx.json {
                        eprintln!("{} {name}: {e:#}", paint(RED, "✗"));
                    }
                    results.push(CloneUpdate::Failed {
                        clone: name.clone(),
                        error: format!("{e:#}"),
                    });
                }
            }
            continue;
        }
        let mut res = match mode {
            Mode::Continue => c.update_continue(name, r),
            _ => c.update(name, &opts, r),
        };
        // Offered only to a person at a terminal, one clone at a time.
        if let Err(e) = &res
            && matches!(
                clove_core::Refusal::of(e),
                Some(clove_core::Refusal::Dirty { .. })
            )
            && names.len() == 1
            && !a.no_autostash
            && ctx.interactive()
            && ask(
                "Set the changes aside and reapply them after this update?",
                &[format!("{name} has uncommitted changes")],
                false,
            )?
        {
            let once = UpdateOptions {
                autostash: Some(true),
                ..opts.clone()
            };
            res = c.update(name, &once, r);
        }
        match res {
            Ok(u) => {
                let conflict = matches!(u, Update::Conflict { .. });
                if !ctx.json {
                    print_update(name, &u);
                }
                results.push(CloneUpdate::Updated {
                    clone: name.clone(),
                    update: u,
                });
                // Offered only to a person at a terminal, one clone at a time.
                if conflict && names.len() == 1 && ctx.interactive() && c.config.update.resolver.is_some() {
                    let who =
                        clove_core::update::resolver_name(c.config.update.resolver.as_deref().unwrap_or(""));
                    if a.resolve || ask(&format!("Resolve with {who}?"), &[], false)? {
                        return run_resolver(ctx, &c, name);
                    }
                }
                if conflict {
                    trouble = true;
                }
            }
            Err(e) => {
                trouble = true;
                if !ctx.json {
                    eprintln!("{} {name}: {e:#}", paint(RED, "✗"));
                }
                results.push(CloneUpdate::Failed {
                    clone: name.clone(),
                    error: format!("{e:#}"),
                });
            }
        }
    }
    if ctx.json {
        output::emit(&results)?;
    }
    if trouble {
        return Err(Reported.into());
    }
    Ok(())
}

/// Runs the resolver in the clone, in this terminal, then says where the
/// update stands: finished, or still stopped on conflicts.
fn run_resolver(ctx: &Ctx, c: &Clove, name: &str) -> Result<()> {
    let (who, mut cmd) = c.resolver_command(name)?;
    eprintln!("{} starting {who} in {name}", paint(MAGENTA, "→"));
    let status = cmd.status().with_context(|| format!("starting {who}"))?;
    let Some(op) = c.info(name, false)?.operation else {
        eprintln!("{} {name}: update finished", paint(GREEN, "✓"));
        return Ok(());
    };
    let (cont, abort) = (
        format!("clove update --continue {name}"),
        format!("clove update --abort {name}"),
    );
    if ctx.json {
        bail!(
            "{name}: the {} is still stopped on conflicts ({who} exited {status}); fix them, `git add` them, then {cont} (or {abort})",
            op.word()
        );
    }
    eprintln!(
        "{} {name}: the {} is still stopped on conflicts ({who} exited {status}); fix them, `git add` them, then {} (or {abort})",
        paint(YELLOW, "!"),
        op.word(),
        paint(BOLD, cont),
    );
    Err(Reported.into())
}

fn print_update(name: &str, u: &Update) {
    match u {
        Update::UpToDate { base } => eprintln!("{} {name}: up to date with {base}", paint(GREEN, "✓")),
        Update::Updated {
            base,
            strategy,
            commits,
            hint,
            failed_steps,
        } => {
            let what = match strategy {
                Strategy::Rebase => "rebased onto",
                Strategy::Merge => "merged",
            };
            let n = commits
                .map(|n| format!(" ({n} new commit{})", plural(n as usize)))
                .unwrap_or_default();
            eprintln!("{} {name}: {what} {base}{n}", paint(GREEN, "✓"));
            if !failed_steps.is_empty() {
                eprintln!(
                    "  {} setup failed: {}",
                    paint(YELLOW, "!"),
                    failed_steps.join(", ")
                );
            }
            if let Some(h) = hint {
                eprintln!("  {}", paint(DIM, h));
            }
        }
        Update::Conflict { strategy, files, .. } => {
            eprintln!(
                "{} {name}: {} stopped on conflicts in {} file{}:",
                paint(YELLOW, "!"),
                strategy.word(),
                files.len(),
                plural(files.len())
            );
            for f in files {
                eprintln!("    {f}");
            }
            eprintln!(
                "  fix them and `git add` them, then {} (or clove update --abort {name}); clove update --resolve {name} hands them to Claude",
                paint(BOLD, format!("clove update --continue {name}")),
            );
        }
    }
}
