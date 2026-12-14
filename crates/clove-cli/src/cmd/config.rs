use crate::args::{ConfigAction, ConfigArgs, layer_is_team};
use crate::ctx::Ctx;
use crate::output;
use crate::render::*;
use anstream::{eprintln, println};
use anyhow::{Context, Result, bail};
use clove_core::Clove;
use clove_core::settings;
use std::path::Path;

pub fn config(ctx: &Ctx, a: &ConfigArgs) -> Result<()> {
    if let Some(action) = &a.action {
        return config_action(ctx, action);
    }
    let c = ctx.repo()?;
    if let Some(layer) = a.edit {
        let paths = clove_core::config::layer_paths(&c.root, &c.name);
        let path = &paths[layer as usize].1;
        clove_core::config::ensure_file(path)?;
        edit_file(path)?;
        // Parse it back so a typo shows now, not at the next `clove new`.
        Clove::open(&c.root).with_context(|| format!("{} has a problem", tilde(path)))?;
        eprintln!("{} {}", paint(GREEN, "✓"), tilde(path));
        if layer_is_team(layer) {
            eprintln!("{}", paint(DIM, "commit .clove.toml to share it with the team"));
        }
        return Ok(());
    }
    if a.write {
        let path = c.root.join(clove_core::config::REPO_FILE);
        if path.exists() {
            bail!("{} already exists", path.display());
        }
        std::fs::write(&path, c.config.to_repo_toml())?;
        eprintln!("{} wrote {}", paint(GREEN, "✓"), tilde(&path));
        return Ok(());
    }
    if ctx.json {
        return output::emit(&c.config);
    }
    // Where settings come from, then the resolved result as TOML.
    eprintln!("{}", paint(DIM, "config files, later ones win:"));
    let layers = clove_core::config::layer_paths(&c.root, &c.name);
    let pw = layers
        .iter()
        .map(|(_, p)| tilde(p).chars().count())
        .max()
        .unwrap_or(0);
    for ((label, path), flag) in layers.iter().zip(["--edit all", "--edit team", "--edit"]) {
        let mark = if path.exists() {
            paint(GREEN, "●")
        } else {
            paint(DIM, "○")
        };
        eprintln!(
            "  {mark} {:<15} {:<pw$}  {}",
            label,
            tilde(path),
            paint(DIM, format!("clove config {flag}"))
        );
    }
    let svc = clove_core::service::installed().iter().all(|(_, on)| *on);
    let shell = std::env::var_os("CLOVE_CD_FILE").is_some();
    eprintln!(
        "{}",
        paint(
            DIM,
            format!(
                "service {} · shell integration {} · state {}\n",
                if svc { "on" } else { "off (clove service install)" },
                if shell {
                    "on"
                } else {
                    "off (clove shell-init --install)"
                },
                tilde(&clove_core::state_home())
            )
        )
    );
    if !c.config.steps.is_empty() {
        eprintln!("{}", paint(DIM, "steps, in run order:"));
        let w = c.config.steps.iter().map(|s| s.name.len()).max().unwrap_or(0);
        for (s, o) in c.config.steps.iter().zip(&c.config.step_origins) {
            eprintln!("  {:<w$}  {}", s.name, paint(DIM, o.label()));
        }
        for o in &c.config.step_overlaps {
            eprintln!("  {} {}", paint(YELLOW, "!"), o.message());
        }
    }
    crate::cmd::init::print_nested_notes(&c.config.nested.notes);
    eprintln!();
    print!("{}", c.config.to_repo_toml());
    if c.config.steps_detected {
        eprintln!(
            "{}",
            paint(
                DIM,
                "# steps detected; `clove config --write` saves them to .clove.toml"
            )
        );
    }
    Ok(())
}

fn config_action(ctx: &Ctx, action: &ConfigAction) -> Result<()> {
    let c = ctx.repo()?;
    match action {
        ConfigAction::Get { key } => {
            let states = settings::fields(&c.root, &c.name, &c.config)?;
            if let Some(k) = key {
                let s = states
                    .into_iter()
                    .find(|s| s.field.key == k.as_str())
                    .context("unknown setting")?;
                if ctx.json {
                    return output::emit(&s);
                }
                println!("{}", s.effective);
                return Ok(());
            }
            if ctx.json {
                return output::emit(&states);
            }
            // Paths under home print as ~/..., and long values end in an ellipsis.
            const MAX: usize = 48;
            let shown = |s: &settings::FieldState| {
                let v = if s.effective.starts_with('/') {
                    tilde(Path::new(&s.effective))
                } else {
                    s.effective.clone()
                };
                if v.chars().count() > MAX {
                    format!("{}…", v.chars().take(MAX - 1).collect::<String>())
                } else {
                    v
                }
            };
            let kw = states.iter().map(|s| s.field.key.len()).max().unwrap_or(0);
            let vw = states.iter().map(|s| shown(s).chars().count()).max().unwrap_or(0);
            for s in &states {
                let from = s.source.map(|l| l.label()).unwrap_or("default");
                println!("{:<kw$}  {:<vw$}  {}", s.field.key, shown(s), paint(DIM, from));
            }
        }
        ConfigAction::Set { key, value, layer } => {
            let l = settings::Layer::ALL[*layer as usize];
            let path = l.path(&c.root, &c.name);
            let shown = settings::set(&path, key, value)?;
            if ctx.json {
                return output::emit(&output::ConfigSet {
                    key,
                    value: shown,
                    path,
                });
            }
            eprintln!(
                "{} {key} = {shown}  {}",
                paint(GREEN, "✓"),
                paint(DIM, tilde(&path))
            );
            shadowed_note(&c, key, l)?;
            if layer_is_team(*layer) {
                eprintln!("{}", paint(DIM, "commit .clove.toml to share it with the team"));
            }
        }
        ConfigAction::Unset { key, layer } => {
            let l = settings::Layer::ALL[*layer as usize];
            let path = l.path(&c.root, &c.name);
            let removed = settings::unset(&path, key)?;
            if ctx.json {
                return output::emit(&output::ConfigUnset { key, removed, path });
            }
            if removed {
                eprintln!("{} unset {key}  {}", paint(GREEN, "✓"), paint(DIM, tilde(&path)));
            } else {
                eprintln!("{}", paint(DIM, format!("{key} is not set in {}", tilde(&path))));
            }
        }
    }
    Ok(())
}

/// Warns when a later layer still overrides what was just written.
fn shadowed_note(c: &Clove, key: &str, wrote: settings::Layer) -> Result<()> {
    let c = Clove::open(&c.root)?;
    let states = settings::fields(&c.root, &c.name, &c.config)?;
    if let Some(s) = states.iter().find(|s| s.field.key == key)
        && let Some(src) = s.source
        && src.index() > wrote.index()
    {
        eprintln!(
            "{} {} sets {key} = {}, which wins",
            paint(YELLOW, "!"),
            src.label(),
            s.effective
        );
    }
    Ok(())
}

/// Opens a file in $VISUAL/$EDITOR, or the default text editor on macOS.
fn edit_file(path: &Path) -> Result<()> {
    let editor = ["VISUAL", "EDITOR"]
        .iter()
        .filter_map(|v| std::env::var(v).ok())
        .find(|v| !v.trim().is_empty());
    let status = match editor {
        // $EDITOR may carry flags ("code -w"), so let the shell split it.
        Some(ed) => std::process::Command::new("sh")
            .arg("-c")
            .arg(format!("{ed} \"$1\""))
            .arg("sh")
            .arg(path)
            .status()?,
        None if cfg!(target_os = "macos") => {
            std::process::Command::new("open").arg("-t").arg(path).status()?
        }
        None => bail!("set $EDITOR, or edit {} yourself", path.display()),
    };
    if !status.success() {
        bail!("editor exited with {status}");
    }
    Ok(())
}
