use crate::args::{MachinesAction, MachinesArgs, OnArgs};
use crate::ctx::Ctx;
use crate::output;
use crate::render::*;
use anstream::{eprintln, println};
use anyhow::{Result, bail};
use clove_core::machines::{self, Machine};
use std::os::unix::process::CommandExt;

pub fn machines(ctx: &Ctx, a: &MachinesArgs) -> Result<()> {
    match &a.action {
        None => {
            let all = machines::list()?;
            if ctx.json {
                return output::emit(&all);
            }
            if all.is_empty() {
                eprintln!("no machines yet: clove machines add <name> <ssh destination>");
            }
            for m in all {
                let via = m.clove.map(|c| format!(" ({c})")).unwrap_or_default();
                println!(
                    "  {}  {}{}",
                    paint(BOLD, &m.name),
                    paint(DIM, &m.ssh),
                    paint(DIM, via)
                );
            }
        }
        Some(MachinesAction::Add {
            name,
            ssh,
            clove,
            icon,
            color,
        }) => {
            let m = Machine {
                name: name.clone(),
                ssh: ssh.clone(),
                clove: clove.clone(),
                icon: icon.clone(),
                color: color.clone(),
            };
            machines::add(m.clone())?;
            if ctx.json {
                return output::emit(&m);
            }
            eprintln!(
                "{} added {name}: `clove machines check {name}` connects, `clove on {name}` opens its TUI",
                paint(GREEN, "✓")
            );
        }
        Some(MachinesAction::Rename { name, new_name }) => {
            if !machines::rename(name, new_name)? {
                bail!("no machine named {name}");
            }
            if ctx.json {
                return output::emit(&machines::get(new_name)?);
            }
            eprintln!("{} renamed {name} to {new_name}", paint(GREEN, "✓"));
        }
        Some(MachinesAction::Remove { name }) => {
            if !machines::remove(name)? {
                bail!("no machine named {name}");
            }
            if ctx.json {
                return output::emit(&serde_json::json!({ "removed": name }));
            }
            eprintln!("{} removed {name}", paint(GREEN, "✓"));
        }
        Some(MachinesAction::Install { name }) => {
            eprintln!("installing clove on {name}…");
            let done = clove_api::install::install(name, None)?;
            if ctx.json {
                return output::emit(&done);
            }
            eprintln!(
                "{} {} at {} on {name}; `clove on {name} doctor` checks the rest",
                paint(GREEN, "✓"),
                done.version,
                done.path
            );
        }
        Some(MachinesAction::Check { name }) => {
            let m = machines::get(name)?;
            let c = clove_api::client::Client::connect(&m, |_, _| {})?;
            let repos = c
                .call("repo_list", serde_json::Value::Null)
                .map_err(|e| anyhow::anyhow!(e.message))?;
            let n = repos.as_array().map_or(0, Vec::len);
            if ctx.json {
                return output::emit(&serde_json::json!({ "machine": m, "hello": c.hello, "repos": n }));
            }
            let h = &c.hello;
            println!(
                "{} {name}: clove {} on {} ({}), {n} repo{}",
                paint(GREEN, "✓"),
                h.version,
                h.host,
                h.os,
                if n == 1 { "" } else { "s" }
            );
        }
    }
    Ok(())
}

/// Replaces this process with `ssh <machine> clove <args>`, with a terminal
/// when this one has one, so the TUI and prompts work there.
pub fn on(ctx: &Ctx, a: &OnArgs) -> Result<()> {
    let m = machines::get(&a.machine)?;
    let mut args = a.args.clone();
    if ctx.json && !args.iter().any(|x| x == "--json") {
        args.push("--json".into());
    }
    let tty = crate::ctx::tty() && std::io::IsTerminal::is_terminal(&std::io::stdin());
    let err = clove_api::client::ssh(&m, &args, tty).exec();
    bail!("run ssh: {err}")
}
