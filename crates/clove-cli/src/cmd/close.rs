use crate::args::CloseArgs;
use crate::ctx::Ctx;
use crate::output;
use crate::render::*;
use crate::shell;
use anstream::eprintln;
use anyhow::{Result, bail};
use clove_core::CloseOptions;

pub fn close(ctx: &Ctx, a: &CloseArgs) -> Result<()> {
    let c = ctx.repo()?;
    let name = c.resolve(&a.clone)?;
    let o = CloseOptions {
        force: a.force,
        keep_remote: a.keep_remote,
        comment: a.comment.clone(),
    };
    let plan = c.close_plan(&name, &o)?;
    if !a.yes {
        if !ctx.interactive() {
            bail!(
                "`clove close` changes GitHub and the remote; pass -y to go ahead: {}",
                plan.steps.join("; ")
            );
        }
        if !ask(&format!("Close {name}?"), &plan.steps, false)? {
            eprintln!("{}", paint(DIM, "nothing changed"));
            return Ok(());
        }
    }
    let done = c.close(&plan, &o, ctx.reporter())?;
    if !done.when_free.is_empty() {
        c.spawn_pending_waiter();
    }
    let mount = c.mount_of(&name);
    if std::env::current_dir().is_ok_and(|d| d.starts_with(&mount)) {
        shell::request_cd(&c.root);
    }
    if ctx.json {
        return output::emit(&done);
    }
    for l in &done.done {
        eprintln!("  {} {l}", paint(GREEN, "✓"));
    }
    Ok(())
}
