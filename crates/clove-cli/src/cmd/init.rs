use crate::args::{DeinitArgs, InitArgs};
use crate::ctx::Ctx;
use crate::output;
use crate::render::*;
use crate::shell;
use anstream::eprintln;
use anyhow::Result;
use clove_core::doctor::{self, Level};
use clove_core::{Clove, Exec};

pub fn init(ctx: &Ctx, a: &InitArgs) -> Result<()> {
    let c = ctx.repo().map_err(|e| {
        anyhow::anyhow!(
            "{e:#}\n  `clove init -C <dir>` sets up another repo; `clove repos --candidates` lists them"
        )
    })?;
    let preview = clove_core::preview::preview_of(&c, doctor::machine());
    if !ctx.json {
        print_plan(&preview);
    }
    let asking = ctx.interactive() && !a.yes && !preview.initialized;
    if !ctx.json && !asking {
        eprintln!();
    }
    if asking {
        let go = ask(
            "Build the golden image now?",
            &["Runs the warm steps once; every clone after it takes about a second.".to_string()],
            true,
        )?;
        if !go {
            eprintln!("{} nothing changed", paint(DIM, "·"));
            return Ok(());
        }
    }
    fstab_prompt(ctx, &c)?;
    clove_core::trap_cancel_signals();
    let meta = c.init(ctx.reporter())?;
    c.spawn_spare_fill();
    if ctx.json {
        return output::emit(&meta);
    }
    timing_bars(&meta.timings);
    eprintln!(
        "\n{} golden image ready in {}. Next: {}",
        paint(GREEN, "●"),
        paint(BOLD, secs(total_ms(&meta.timings))),
        paint(BOLD, "clove new <branch>")
    );
    super::refresh::warn_failed_warm(&meta);
    after_init(ctx)
}

pub fn deinit(ctx: &Ctx, a: &DeinitArgs) -> Result<()> {
    let c = ctx.repo()?;
    if a.all {
        return deinit_all(ctx, &c, a.force);
    }
    c.deinit(ctx.reporter())?;
    clove_core::service::sync()?;
    if ctx.json {
        return output::emit(&output::Deinit { deinit: &c.name });
    }
    Ok(())
}

fn deinit_all(ctx: &Ctx, c: &Clove, force: bool) -> Result<()> {
    // The shell's cwd keeps a clone busy: with shell integration, the
    // wrapper cds to the checkout and runs this again from there.
    let inside = std::env::current_dir().is_ok_and(|d| d.starts_with(c.clone_root()));
    if inside && !force && shell::request_cd_then(&c.root, &["deinit".to_string(), "--all".to_string()]) {
        eprintln!(
            "{} deinit --all {}",
            paint(MAGENTA, "−"),
            paint(DIM, "(after leaving the clone)")
        );
        return Ok(());
    }
    let done = c.deinit_all(force, ctx.reporter())?;
    clove_core::service::sync()?;
    if inside {
        shell::request_cd(&c.root);
    }
    if ctx.json {
        return output::emit(&done);
    }
    let n = done.removed.len();
    let mut what = vec![format!("removed {n} clone{}", plural(n))];
    if done.trash_emptied > 0 {
        what.push(format!("deleted {} from the trash", done.trash_emptied));
    }
    what.push("deleted the golden image".into());
    eprintln!(
        "\n{} {}: {}, freed {}",
        paint(GREEN, "●"),
        paint(BOLD, &c.name),
        what.join(", "),
        clove_core::util::human_bytes(done.freed_bytes)
    );
    eprintln!(
        "  {}",
        paint(
            DIM,
            format!(
                "{} and its branches are untouched; `clove init` sets it up again",
                tilde(&c.root)
            )
        )
    );
    Ok(())
}

/// First-run setup the golden image alone doesn't cover: shell integration and
/// the background service. Asks only in an interactive terminal, so scripts and
/// agents get a hint instead of a prompt.
fn after_init(ctx: &Ctx) -> Result<()> {
    let interactive = ctx.interactive();
    if !shell::active() {
        match shell::detect() {
            Some(sh) if interactive => {
                let yes = ask(
                    "Let clove cd you into new clones and set up their environment?",
                    &[
                        "Inside a clone, your shell gets the clone's environment (e.g. pnpm's store), so `pnpm i` reuses what's installed.".to_string(),
                        format!("Adds one line to {}:", tilde(&shell::rc_path(sh))),
                        shell::rc_line(sh).to_string(),
                    ],
                    true,
                )?;
                if yes {
                    let (path, _) = shell::install(sh)?;
                    eprintln!(
                        "{} added; open a new terminal (or `source {}`)",
                        paint(GREEN, "✓"),
                        tilde(&path)
                    );
                } else {
                    eprintln!("{} skipped; `clove shell-init --install` later", paint(DIM, "·"));
                }
            }
            _ => eprintln!("{} {}", paint(DIM, "·"), shell::HINT),
        }
    }
    if clove_core::service::installed().iter().all(|(_, on)| *on) {
        // Add this repo's FETCH_HEAD to the watch list.
        clove_core::service::sync()?;
        return Ok(());
    }
    if !interactive {
        eprintln!(
            "{} run {} to refresh stale golden images when you pull and remount clones at login",
            paint(DIM, "·"),
            paint(BOLD, "clove service install")
        );
        return Ok(());
    }
    let yes = ask(
        "Keep golden images fresh in the background?",
        &[
            "Refreshes a stale golden image when you fetch or pull, and every 4h.".to_string(),
            format!(
                "Remounts clones after a reboot. Installs {}.",
                clove_core::service::AGENTS
            ),
        ],
        true,
    )?;
    if yes {
        for p in clove_core::service::install(clove_core::service::DEFAULT_EVERY)? {
            eprintln!("{} {}", paint(GREEN, "✓"), tilde(&p));
        }
    } else {
        eprintln!(
            "{} skipped; {} later if you change your mind",
            paint(DIM, "·"),
            paint(BOLD, "clove service install")
        );
    }
    Ok(())
}

/// Linux: offers the /etc/fstab line that lets clove mount the repo's image
/// without sudo. Asks only in an interactive terminal; otherwise prints it.
fn fstab_prompt(ctx: &Ctx, c: &Clove) -> Result<()> {
    let Some(line) = c.missing_fstab_line() else {
        return Ok(());
    };
    let cmd = format!("printf '\\n%s\\n' '{line}' | sudo tee -a /etc/fstab");
    if !ctx.interactive() {
        eprintln!(
            "{} to mount without sudo, add this line to /etc/fstab:\n  {line}\n  {}",
            paint(DIM, "·"),
            paint(BOLD, &cmd)
        );
        return Ok(());
    }
    let yes = ask(
        "Mount clove's image without sudo?",
        &[
            "Adds one line to /etc/fstab (asks for your password once):".to_string(),
            line.clone(),
        ],
        true,
    )?;
    if yes {
        match c.add_fstab_line(&line) {
            Ok(()) => eprintln!("{} added to /etc/fstab: {line}", paint(GREEN, "✓")),
            Err(e) => eprintln!("{} {e:#}; later: {}", paint(YELLOW, "!"), paint(BOLD, &cmd)),
        }
    } else {
        eprintln!(
            "{} skipped; clove will mount through udisks (needs a desktop session). Later: {}",
            paint(DIM, "·"),
            paint(BOLD, &cmd)
        );
    }
    Ok(())
}

fn print_plan(p: &clove_core::InitPreview) {
    eprintln!(
        "{} {}  {}",
        paint(BOLD, "clove init"),
        p.name,
        paint(DIM, tilde(&p.root))
    );
    if p.initialized {
        eprintln!(
            "  {}",
            paint(DIM, "already has a golden image; `clove refresh` updates it")
        );
        eprintln!();
        return;
    }
    if p.base_found {
        eprintln!("  base    {}", p.base);
    } else {
        eprintln!(
            "  base    {} {}",
            p.base,
            paint(YELLOW, "(not found yet; init fetches it)")
        );
    }
    if p.steps.is_empty() {
        eprintln!(
            "  steps   {}",
            paint(
                DIM,
                "none detected: clones get the checkout only (add [[step]] to .clove.toml)"
            )
        );
    } else {
        let src = if p.steps_detected {
            "detected"
        } else {
            "from config"
        };
        eprintln!("  steps   {}", paint(DIM, src));
        let w = p.steps.iter().map(|s| s.name.len()).max().unwrap_or(0);
        for s in &p.steps {
            let cmd = s.warm.as_deref().unwrap_or("(setup only)");
            eprintln!("    {:<w$}  {}", s.name, paint(DIM, cmd));
        }
    }
    print_nested_notes(&p.nested_notes);
    if !p.copy.is_empty() {
        eprintln!("  copy    {}", p.copy.join(", "));
    }
    if p.exec != Exec::None {
        eprintln!("  env     {}", format!("{:?}", p.exec).to_lowercase());
    }
    eprintln!("  clones  {}", tilde(&p.clone_root.join("<name>")));
    eprintln!(
        "  image   {} {}",
        tilde(&p.state),
        paint(DIM, format!("(sparse, up to {})", p.image_size))
    );
    for t in &p.missing_tools {
        eprintln!("  {} {t} isn't on PATH; its step will fail", paint(YELLOW, "!"));
    }
    for m in &p.machine {
        let color = if m.level == Level::Fail { RED } else { YELLOW };
        eprintln!("  {} {}: {}", paint(color, "!"), m.name, m.detail);
    }
}

/// Nested projects detection left out, and why: every dir, so nothing is
/// dropped without a word.
pub fn print_nested_notes(notes: &[clove_core::detect::NestedNote]) {
    for n in notes {
        let mark = if n.warn {
            paint(YELLOW, "!")
        } else {
            paint(DIM, "·")
        };
        eprintln!("  nested  {mark} {}", n.what);
        for d in &n.dirs {
            eprintln!("            {}", paint(DIM, d));
        }
    }
}
