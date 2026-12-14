use super::shell_init::{hint_shell_init, hint_shell_reload};
use crate::args::{CdArgs, EnvArgs, PathArgs, RunArgs};
use crate::ctx::Ctx;
use crate::output;
use crate::shell;
use anstream::{print, println};
use anyhow::{Context, Result};
use clove_core::{Clove, Exec};
use std::path::Path;

pub fn cd(ctx: &Ctx, a: &CdArgs) -> Result<()> {
    let c = ctx.repo()?;
    let path = match &a.clone {
        Some(q) => c.mount(&c.resolve(q)?)?,
        None => c.root.clone(),
    };
    if ctx.json {
        return output::emit(&output::PathOut { path: &path });
    }
    if !shell::request_cd(&path) {
        println!("{}", path.display());
        hint_shell_init();
    } else if shell::outdated() {
        hint_shell_reload();
    }
    Ok(())
}

pub fn path(ctx: &Ctx, a: &PathArgs) -> Result<()> {
    let c = ctx.repo()?;
    let path = c.mount(&c.resolve(&a.clone)?)?;
    if ctx.json {
        return output::emit(&output::PathOut { path: &path });
    }
    println!("{}", path.display());
    Ok(())
}

pub fn env(ctx: &Ctx, a: &EnvArgs) -> Result<()> {
    let c = ctx.repo()?;
    let name = c.resolve(a.clone.as_deref().unwrap_or("."))?;
    let path = c.mount(&name)?;
    let env = c.clone_env(&path, &name);
    if ctx.json {
        return output::emit(&output::EnvOut {
            identity: c.identity(&name)?,
            env,
        });
    }
    print!("{}", clove_core::identity::exports(&env));
    Ok(())
}

pub fn run(ctx: &Ctx, a: &RunArgs) -> Result<()> {
    let c = ctx.repo()?;
    let name = c.resolve(&a.clone)?;
    let path = c.mount(&name)?;
    exec_in(&c, &name, &path, &a.command)
}

/// Replaces this process with `command` inside the clone's environment.
pub fn exec_in(c: &Clove, name: &str, path: &Path, command: &[String]) -> Result<()> {
    use std::os::unix::process::CommandExt;
    let (prog, args): (String, Vec<String>) = match c.config.exec {
        Exec::Direnv => (
            "direnv".into(),
            [vec!["exec".into(), path.display().to_string()], command.to_vec()].concat(),
        ),
        Exec::Mise => (
            "mise".into(),
            [vec!["exec".into(), "--".into()], command.to_vec()].concat(),
        ),
        _ => (command[0].clone(), command[1..].to_vec()),
    };
    let err = std::process::Command::new(&prog)
        .args(&args)
        .current_dir(path)
        .envs(c.clone_env(path, name))
        .exec();
    Err(err).with_context(|| format!("exec {prog}"))
}
