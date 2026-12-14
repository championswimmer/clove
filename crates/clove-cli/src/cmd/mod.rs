mod agents;
mod checkpoints;
mod close;
mod config;
mod diff;
mod doctor;
mod du;
mod goto;
mod groups;
mod hook;
pub(crate) mod init;
mod list;
mod machines;
mod mount;
mod new;
mod prs;
mod prune;
mod ps;
mod refresh;
mod remove;
mod rename;
mod repos;
mod service;
mod sessions;
mod shell_init;
mod stats;
mod status;
mod suggest;
mod trash;
mod update;

use crate::args::Cmd;
use crate::ctx::Ctx;
use anyhow::Result;

pub fn run(ctx: &Ctx, cmd: Option<&Cmd>) -> Result<()> {
    let Some(cmd) = cmd else {
        // In a terminal, the bare command is the TUI (like lazygit, k9s);
        // piped, it prints help. With no repo to show, the TUI opens on its
        // add-repo screen.
        if ctx.interactive() {
            return tui(ctx);
        }
        return status::home(ctx);
    };
    match cmd {
        Cmd::Init(a) => init::init(ctx, a),
        Cmd::New(a) => new::new(ctx, a),
        Cmd::List(a) => list::list(ctx, a),
        Cmd::Adopt(a) => new::adopt(ctx, a),
        Cmd::Remove(a) => remove::remove(ctx, a),
        Cmd::Close(a) => close::close(ctx, a),
        Cmd::Rename(a) => rename::rename(ctx, a),
        Cmd::Group(a) => groups::group(ctx, a),
        Cmd::Groups => groups::groups(ctx),
        Cmd::Restore(a) => trash::restore(ctx, a),
        Cmd::Trash(a) => trash::trash(ctx, a),
        Cmd::Cd(a) => goto::cd(ctx, a),
        Cmd::Path(a) => goto::path(ctx, a),
        Cmd::Env(a) => goto::env(ctx, a),
        Cmd::Diff(a) => diff::diff(ctx, a),
        Cmd::Run(a) => goto::run(ctx, a),
        Cmd::Refresh(a) => refresh::refresh(ctx, a),
        Cmd::WatchPrs(a) => prune::watch_prs(ctx, a),
        Cmd::Setup(a) => update::setup(ctx, a),
        Cmd::Update(a) => update::update(ctx, a),
        Cmd::Checkpoint(a) => checkpoints::checkpoint(ctx, a),
        Cmd::Checkpoints(a) => checkpoints::list(ctx, a),
        Cmd::Rewind(a) => checkpoints::rewind(ctx, a),
        Cmd::Fork(a) => new::fork(ctx, a),
        Cmd::Ps(a) => ps::ps(ctx, a),
        Cmd::Prs(a) => prs::prs(ctx, a),
        Cmd::Sessions(a) => sessions::sessions(ctx, a),
        Cmd::Status => status::status(ctx),
        Cmd::Mount(a) => mount::mount(ctx, a),
        Cmd::Unmount(a) => mount::unmount(ctx, a),
        Cmd::Doctor => doctor::doctor(ctx),
        Cmd::Prune(a) => prune::prune(ctx, a),
        Cmd::Log(a) => prune::log(ctx, a),
        Cmd::Stats(a) => stats::stats(ctx, a),
        Cmd::Du(a) => du::du(ctx, a),
        Cmd::Suggest(a) => suggest::suggest(ctx, a),
        Cmd::Gc(a) => prune::gc(ctx, a),
        Cmd::Config(a) => config::config(ctx, a),
        Cmd::Repos(a) => repos::repos(ctx, a),
        Cmd::CheckPrs => ctx.repo()?.merge_checks(false).map(drop),
        Cmd::RemovePending => prune::remove_pending(ctx),
        Cmd::Spare(a) => mount::spare(ctx, a),
        Cmd::Deinit(a) => init::deinit(ctx, a),
        Cmd::Service(a) => service::service(ctx, a),
        Cmd::Agents(a) => agents::agents(ctx, a),
        Cmd::Guide => agents::guide(),
        Cmd::Hook(a) => hook::hook(a),
        Cmd::ShellInit(a) => shell_init::shell_init(a),
        Cmd::Tui => tui(ctx),
        Cmd::Machines(a) => machines::machines(ctx, a),
        Cmd::On(a) => machines::on(ctx, a),
        Cmd::Serve(_) => clove_api::serve::run(),
        Cmd::Upgrade(a) => service::upgrade(ctx, a),
    }
}

fn tui(ctx: &Ctx) -> Result<()> {
    clove_tui::run(&ctx.dir()?)
}
