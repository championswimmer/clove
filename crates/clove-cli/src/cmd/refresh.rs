use super::prune::after_prune;
use super::service::heal_service;
use crate::args::RefreshArgs;
use crate::ctx::{Ctx, Reported};
use crate::output::{self, RefreshCancel, RepoRefresh};
use crate::render::*;
use anstream::eprintln;
use anyhow::Result;

pub fn refresh(ctx: &Ctx, a: &RefreshArgs) -> Result<()> {
    if a.cancel {
        return cancel(ctx, a);
    }
    if a.follow {
        return follow(ctx);
    }
    if a.all_repos {
        heal_service();
    }
    clove_core::trap_cancel_signals();
    let r = ctx.reporter();
    let mut metas = vec![];
    let mut failed = false;
    for c in &ctx.targets(a.all_repos)? {
        if clove_core::signalled() {
            break;
        }
        if a.prs {
            // Background only: unmounted clones are not mounted to look inside.
            if c.config.prune.auto {
                // Checks too, and records each removal in the history.
                after_prune(c, c.auto_prune(r).ok(), ctx.json);
            } else {
                let _ = c.merge_checks(false);
            }
        }
        if a.if_stale {
            let _ = c.fetch_if_due();
            let fresh = c.freshness().ok().flatten();
            let skip = match &fresh {
                None => Some("no golden image".to_string()),
                Some(f) if f.refreshing.is_some() => Some("already refreshing".into()),
                Some(f) if f.stale && f.cancelled_at.is_some() => Some(
                    "refresh cancelled at this base commit; waits for new commits (`clove refresh` runs it now)".into(),
                ),
                Some(f) if !f.stale => Some("fresh".into()),
                _ => None,
            };
            if let Some(why) = skip {
                if !ctx.json {
                    eprintln!("{} {} {}", paint(DIM, "·"), c.name, paint(DIM, &why));
                }
                metas.push(RepoRefresh::Skipped {
                    repo: c.name.clone(),
                    skipped: why,
                });
                continue;
            }
        }
        if !ctx.json {
            eprintln!("{} {}", paint(BOLD, "refresh"), c.name);
        }
        match c.refresh_with(&clove_core::RefreshOptions { full: a.full }, r) {
            Ok(meta) => {
                c.spawn_spare_fill();
                if !ctx.json {
                    timing_bars(&meta.timings);
                    eprintln!(
                        "{} golden gen {} at {} ({})\n",
                        paint(GREEN, "●"),
                        meta.generation,
                        &meta.commit[..10],
                        secs(total_ms(&meta.timings))
                    );
                    warn_failed_warm(&meta);
                }
                metas.push(RepoRefresh::Golden {
                    repo: c.name.clone(),
                    golden: meta,
                });
            }
            Err(e) if a.all_repos => {
                failed = true;
                eprintln!("{} {}: {e:#}", paint(RED, "error:"), c.name);
                metas.push(RepoRefresh::Failed {
                    repo: c.name.clone(),
                    error: format!("{e:#}"),
                });
            }
            Err(e) => return Err(e),
        }
    }
    if ctx.json {
        if a.all_repos {
            output::emit(&metas)?;
        } else {
            // One repo: its golden meta, or null when skipped.
            match metas.first() {
                Some(RepoRefresh::Golden { golden, .. }) => output::emit(golden)?,
                _ => output::emit(&())?,
            }
        }
    }
    if failed {
        return Err(Reported.into());
    }
    Ok(())
}

/// `--cancel`: asks the running refresh to stop and waits a little for it.
fn cancel(ctx: &Ctx, a: &RefreshArgs) -> Result<()> {
    let mut out = vec![];
    for c in &ctx.targets(a.all_repos)? {
        let gen_now = c.current_generation().ok().flatten();
        let Some(p) = c.cancel_refresh()? else {
            if !ctx.json {
                eprintln!(
                    "{} {} {}",
                    paint(DIM, "·"),
                    c.name,
                    paint(DIM, "no refresh running")
                );
            }
            out.push(RefreshCancel {
                repo: c.name.clone(),
                cancelled: None,
                stopped: true,
            });
            continue;
        };
        if !ctx.json {
            eprintln!(
                "{} {}: cancelling {}",
                paint(BOLD, "refresh"),
                c.name,
                p.describe()
            );
        }
        let stopped = c.wait_refresh_stopped(std::time::Duration::from_secs(20));
        if !ctx.json {
            let image = match gen_now {
                Some(g) => format!("the golden image stays at gen {g}"),
                None => "no golden image was built".into(),
            };
            if stopped {
                eprintln!("{} cancelled; {image}", paint(GREEN, "●"));
            } else {
                eprintln!(
                    "{} asked it to stop; it is still finishing its step (pid {})",
                    paint(YELLOW, "!"),
                    p.pid
                );
            }
        }
        out.push(RefreshCancel {
            repo: c.name.clone(),
            cancelled: Some(p),
            stopped,
        });
    }
    if ctx.json {
        if a.all_repos {
            output::emit(&out)?;
        } else if let Some(one) = out.first() {
            output::emit(one)?;
        }
    }
    Ok(())
}

/// `--follow`: shows the running build's steps as they go, until it ends.
/// Exits 1 when it fails or is cancelled.
fn follow(ctx: &Ctx) -> Result<()> {
    use clove_core::{Event, RefreshOutcome, RefreshStepState as S};
    use std::collections::HashMap;
    use std::time::{Duration, Instant};
    let c = ctx.repo()?;
    let Some(first) = c.refresh_progress() else {
        if ctx.json {
            return output::emit(&());
        }
        eprintln!(
            "{} {} {}",
            paint(DIM, "·"),
            c.name,
            paint(DIM, "no refresh running")
        );
        return Ok(());
    };
    if !ctx.json {
        eprintln!(
            "{} {}: following {}",
            paint(BOLD, "refresh"),
            c.name,
            first.describe()
        );
    }
    let term = crate::render::TermReporter::new(ctx.verbose);
    let r: &dyn clove_core::Reporter = if ctx.json { &clove_core::Silent } else { &term };
    let mut seen: HashMap<String, S> = HashMap::new();
    let mut last_line = String::new();
    while let Some(p) = c
        .refresh_progress()
        .filter(|p| p.pid == first.pid && p.since == first.since)
    {
        for s in &p.steps {
            let was = seen.get(&s.name).copied().unwrap_or(S::Pending);
            if was == s.state {
                continue;
            }
            seen.insert(s.name.clone(), s.state);
            let step = s.name.clone();
            match s.state {
                S::Pending => {}
                S::Running if !ctx.json => {
                    let ago = clove_core::util::now_unix().saturating_sub(s.started_at.unwrap_or(0));
                    let since = Instant::now()
                        .checked_sub(Duration::from_secs(ago))
                        .unwrap_or_else(Instant::now);
                    term.started_at(&step, since);
                }
                S::Running => {}
                S::Done => {
                    if was != S::Running {
                        r.event(Event::Start { step: step.clone() });
                    }
                    r.event(Event::Done {
                        step,
                        took: Duration::from_millis(s.ms.unwrap_or(0.0) as u64),
                    });
                }
                S::Unchanged => r.event(Event::Skip {
                    step,
                    reason: format!("unchanged since gen {}", s.since_gen.unwrap_or(0)),
                }),
                S::Skipped => r.event(Event::Skip {
                    step,
                    reason: s.detail.clone().unwrap_or_default(),
                }),
                S::Failed | S::Cancelled => r.event(Event::Warn {
                    message: s.detail.clone().unwrap_or_else(|| format!("{step} failed")),
                }),
            }
        }
        if let Some(running) = p.steps.iter().find(|s| s.state == S::Running)
            && let Some(line) = c.refresh_log(1).pop()
            && let Some(out) = line.strip_prefix("    │ ")
            && out != last_line
        {
            last_line = out.to_string();
            r.event(Event::Output {
                step: running.name.clone(),
                line: last_line.clone(),
            });
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    drop(term);
    let run = c
        .last_refresh()
        .filter(|run| run.pid == first.pid && Some(run.since) == first.since);
    if ctx.json {
        output::emit(&run)?;
    }
    match run.as_ref().and_then(|run| run.outcome) {
        Some(RefreshOutcome::Done) => {
            if !ctx.json
                && let Some(meta) = c.golden_meta()?
            {
                eprintln!(
                    "{} golden gen {} at {} ({})\n",
                    paint(GREEN, "●"),
                    meta.generation,
                    &meta.commit[..10],
                    secs(total_ms(&meta.timings))
                );
            }
            Ok(())
        }
        Some(RefreshOutcome::Cancelled) => {
            if !ctx.json {
                eprintln!(
                    "{} cancelled; the golden image stays as it was",
                    paint(YELLOW, "■")
                );
            }
            Err(Reported.into())
        }
        _ => {
            if !ctx.json {
                let why = run.and_then(|r| r.error).unwrap_or_else(|| "it stopped".into());
                eprintln!("{} the refresh failed: {why}", paint(RED, "error:"));
            }
            Err(Reported.into())
        }
    }
}

/// Detected nested projects whose warm failed: the image was built without them.
pub fn warn_failed_warm(meta: &clove_core::GoldenMeta) {
    if !meta.failed_steps.is_empty() {
        eprintln!(
            "{} built without {}: their warm failed {}\n",
            paint(YELLOW, "!"),
            meta.failed_steps.join(", "),
            paint(DIM, "(clove doctor)")
        );
    }
}
