//! What coding agents need to know about clove, and installing it where they
//! read it: skills, global instruction blocks, and hooks or extensions.

use std::ffi::{CString, OsStr};
use std::io::ErrorKind;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};
use std::time::UNIX_EPOCH;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::sessions::SessionSource;

/// `clove guide`: everything an agent needs, for this version of clove.
pub const GUIDE: &str = r#"# clove: copy-on-write git worktrees

clove makes a ready worktree (a "clone") of a repo in about a second, with
dependencies installed and the dev environment set up, by copying a
prepared "golden image" instead of checking out and installing again.

## When to use it

In a repo clove manages (`clove repos` lists them; `clove status` in the repo
says so), use a clone wherever you would use `git worktree add`: a separate
branch to work on, a PR to review or test, parallel work next to another
agent. Never `git worktree add` there. In other repos, clove isn't set up;
use git as usual.

## Make one

    clove new <branch> --json      # prints {"path": ..., "branch": ...}
    clove new pr:123 --json        # check out pull request #123
    clove new -b origin/main x     # new branch x from a given start point

A missing branch is created from the base (usually origin/main). Work in the
printed `path` like any git worktree: edit, commit, push, open PRs. Clones
are named after the branch, with `/` turned into `-`.

## Work in it

    clove path <clone>             # its path, mounting it if needed
    clove run <clone> -- <cmd>     # run a command there, in its dev environment
    clove env [clone] --json       # CLOVE_CLONE, CLOVE_PORT_OFFSET (dev server ports), ...
    clove setup                    # after a pull/rebase changed lockfiles: reinstall what changed
    clove ls --json                # clones with branch, changes, PR state
    clove stats --json             # how long clones take, and which step took it
    clove schedule --json          # what clove does on its own and when: fetches, refreshes, auto-prune, trash
    clove diff <clone> --stat      # what it changed against the base (--json: per file and package)
    clove rename <clone> <name>    # rename it; the branch follows if named after it and unpushed
    clove rename <clone> --branch <b>  # rename only its branch; the folder stays

`clove cd <clone>` only works in an interactive shell with clove's shell
integration; use `clove path` from scripts and agents.

A clone's folder is empty while it is unmounted: after a reboot, or when
the service unmounted it for being idle (`mount.idle_after`). `clove path`,
`clove run` and `clove cd` mount it again; then cd into it anew.

Language servers start from where your session started. If that is the
main checkout, they load the clone's files without their module or
workspace. Errors like gopls `BrokenImport` or "No packages found" on the
clone's files are expected noise then: trust builds and tests run in the
clone. Start the session in the clone (or open it as
the editor's root) to get real diagnostics. Don't add a `go.work` or
similar file to the main checkout to silence them.

Renaming moves the clone's folder, so its path changes: use the `path` that
`clove rename --json` prints. It refuses while a process (a shell, editor,
dev server or another agent) works in the clone; only rename a clone you
made, and don't pass `--force` unless the user asked. `--keep-branch` leaves
the branch alone; `--branch <b>` renames it even if it was pushed. With
`--branch` and no new name, only the branch is renamed: the path stays, and
nothing using the clone stops it.

## Groups

    clove new <branch> --group <g> --json   # file the new clone under a group
    clove group <clone>... <g>     # file clones under a group; --clear takes them out, --with-forks moves forks too
    clove groups --json            # groups with their clones, and suggested ones
    clove ls --group <g> --json    # only that group's clones

Groups are the user's own way to sort clones (a clone is in one group at
most; forks join their parent's). When the user asks you to work in a
group, or on a topic that has one, pass `--group` to `clove new`. Don't
regroup, rename (`--rename`) or dissolve (`--ungroup`) groups unless asked.

A clone has the dependencies of the projects clove warms. If a nested
project (its own lockfile, outside the root workspace) has no
`node_modules`, `clove status` or `clove doctor` names it; install it in the
clone as usual (`cd <dir> && pnpm install`) and tell the user it could be
warmed with `nested_installs` or an `[[add_step]]`.

## Tune a repo's setup

    clove suggest --json           # steps learned from what agents ran by hand in clones

Each suggestion is an `[[add_step]]` with its evidence: the clones, sessions,
commands and the errors they fixed. When asked to tune clove for a repo,
use the clove-tune skill if you have it. Otherwise: fix each step's `watch`
paths by reading the repo, test it in a clone you make (`clove new`, see the
failure, run the step, see it pass, `clove rm` it), then show the user the
config diff and ask before writing (`.clove.toml` for the team,
`~/.config/clove/repos/<repo>.toml` for one machine). Never touch other clones.

## Bring it up to date

    clove update [clone]           # fetch the base, rebase onto it, rerun changed setup steps
    clove update --merge           # merge the base instead (default: the update.strategy setting)
    clove update --autostash       # with uncommitted changes: set them aside, reapply after

Without `--autostash`, uncommitted changes are refused, unless the user
turned on their personal `update.autostash` setting; then they are set aside
and reapplied, and `--no-autostash` refuses them anyway. On conflicts it
stops in git's usual rebase or merge state, lists the files (`--json`:
`files`) and exits 1. Fix them, `git add` them, then
`clove update --continue`; `clove update --abort` puts the branch back. After
rebasing a branch that was pushed, push with `git push --force-with-lease`.
`clove update --resolve` hands conflicts to another agent for a person at a
terminal; as an agent, resolve them yourself.

## Remove it

    clove rm <clone>               # unmount it into the trash; branch too, unless unpushed
    clove rm --keep-branch <clone> # keep the branch either way
    clove restore <clone>          # bring it back from the trash, files as they were
    clove trash                    # what the trash holds; `clove trash empty` deletes it
    clove du --json                # disk per clone, shared blocks once, and what removing each frees
    clove close <clone> -y         # close its PR, trash it, delete its branch here and on the remote

`clove close` closes the PR on GitHub, so run it only when the user asks to
drop that work. It keeps a remote branch someone pushed to since.

Only remove clones you made in this session. Others may belong to the user
or to another agent. `clove rm` refuses uncommitted changes; if a process
still uses the clone it is removed as soon as nothing does. Don't pass
`--force` unless the user asked to remove it with its changes: they go to
the trash with the clone, and `clove restore` brings both back for
`trash.keep` (a day by default). With `--purge`, or `trash.keep = "0"`,
they are deleted for good; don't `--purge` or empty the trash unless the
user asked.

`clove sessions <clone>` lists the agent sessions (Claude Code, Codex, pi,
Antigravity) that made a clone, ran in it or on its branch: a quick way to
learn what a clone is for. `clove sessions show <id>` prints one's
conversation. Don't `clove sessions resume` a session unless asked.

`clove ps <clone>` lists what uses a clone (pid, program, the app it runs
in, ports). Don't stop processes you didn't start (`--stop`) unless asked.

## Pull requests that need attention

    clove prs --json               # PRs of this repo's clones (--all: every repo)

Each entry has the clone, the PR number, url and `state` (open, merged,
closed), `attention` (failing
checks by job name, review asking for changes, unresolved review threads,
merge conflicts; null when all is well) and the agent session linked to the
clone. When you work on a clone's PR, run it before you say the PR is ready
and after you push. It reads what clove last fetched from GitHub; the background
service fetches every minute, so a push shows within a minute or two.

Claude Code and Pi are told on their own: on the next prompt or tool call
after something changes, a line like "clove: PR #42 for this clone needs
attention: CI failing in rust-linux" lands in the context. Fix what it
names, or tell the user why not. Clones your session made with `clove new`
count too, wherever you work from. When such a PR is merged or closed you
are told once ("clove: PR #42 for clone feat-x was merged"), even after
clove removed the clone: stop asking anyone to merge it.

## Merged PRs and missing clones

`clove prune` lists clones whose PR merged and removes them on confirmation
(`--apply` skips it). It touches every clone of the repo, so run it only
when the user asks.

With `prune.auto` on (`clove config get prune.auto`), clove's background
service removes merged clones by itself, but only when they are clean, have
nothing after the merged commit, nothing has them open, and git has been
quiet in them for an hour. If a clone you used is gone:

    clove log                      # what was removed, when, by what, why
    clove log --json               # includes the command to restore the branch

Commands on a removed clone also say who removed it and how to get the
branch back.

## Checkpoints and forks (experimental)

    clove checkpoint <clone> [name]   # freeze files (ignored too), index, HEAD in ~0.1s
    clove checkpoints <clone>         # list them, with the disk each one holds
    clove rewind <clone> [name]       # put one back (~1.5s); undo: `clove rewind <clone> before-rewind`
    clove fork <clone> a b c          # new clones of its current state, uncommitted work included

## Other commands

    clove status                  # golden image age, clones, disk use
    clove refresh                  # rebuild the golden image now (the service does it on its own)
    clove adopt <path>             # turn a plain git worktree into a clone, uncommitted changes too
    clove mount / clove unmount    # after a reboot the service remounts clones at login
    clove gc                       # leftovers from interrupted operations
    clove doctor                   # machine and repo checks
    clove config                   # settings and the files they come from
    clove suggest                  # setup steps learned from agent sessions in clones
    clove init / clove deinit      # set a repo up, or remove clove from it (ask the user first)
    clove deinit --all             # every clone, the trash, then deinit; refuses unsaved work without --force
    clove machines                 # other computers clove runs on over ssh (add, rename, check)
    clove on <machine> <command>   # run a clove command on one of them, e.g. `clove on lab ls --json`
    clove serve --stdio            # what the desktop app runs over ssh; not for direct use

Every command takes `--json`. Output for people goes to stderr; with
`--json`, stdout carries only JSON.
"#;

/// The instructions-file block: enough to reach for clove at the right time.
const BLOCK: &str = "\
## clove
In repos clove manages (`clove repos` lists them), make worktrees with `clove new <branch> --json` (ready in ~1s with dependencies installed; prints the path), never `git worktree add`. Run `clove guide` before using clove: it covers running commands in a clone, removing only your own clones, and finding clones the service pruned after their PR merged (`clove log`). Working on a clone's PR, `clove prs --json` says if checks fail, review asks for changes or it conflicts.";

const BEGIN: &str =
    "<!-- clove:begin (written by `clove agents install`; `clove agents remove` takes it out) -->";
const END: &str = "<!-- clove:end -->";

macro_rules! legacy_skill {
    () => {
        "\
---
name: clove
description: Use when you need a separate git worktree or branch checkout (instead of git worktree add), work in a clove clone (under <repo>.clove/), or a clove clone went missing. clove makes ready worktrees with dependencies installed in ~1s.
---

# clove

Run `clove guide` first and follow it: it matches the installed version.

- In repos clove manages (`clove repos`): `clove new <branch> --json` instead of `git worktree add`; use the printed path.
- `clove run <clone> -- <cmd>` runs in the clone's dev environment; `clove path <clone>` prints its path.
- Remove only clones you made: `clove rm <clone>`. Run `clove prune` only when asked.
- A clone gone? `clove log` says who removed it (often auto-prune after its PR merged) and how to get the branch back.
"
    };
}

const LEGACY_SKILL: &str = legacy_skill!();
const SKILL_MARKER: &str = "<!-- clove:managed -->";
const SKILL: &str = concat!(legacy_skill!(), "\n<!-- clove:managed -->\n");
/// `clove-tune`: turns `clove suggest` into tested steps.
const TUNE_SKILL: &str = concat!(include_str!("skills/clove-tune.md"), "\n<!-- clove:managed -->\n");

const HOOK_CREATE: &str = "clove hook worktree-create";
const HOOK_REMOVE: &str = "clove hook worktree-remove";
const HOOK_ATTENTION: &str = "clove hook attention";

pub const OPENCODE_PLUGIN: &str = include_str!("plugins/opencode.js");
pub const PI_EXTENSION: &str = include_str!("plugins/pi.js");
pub const OPENCODE_SKIPPED_NOTICE: &str = "OpenCode skipped: the clove plugin requires OpenCode V2 (stable 2.x) on PATH. Update OpenCode and rerun `clove agents install`.";

/// One coding agent clove knows: how the UIs show it, what `clove agents
/// install` manages for it, and where its sessions come from.
pub struct Agent {
    /// Stable id: in the session index, `--json`, and the app's icons.
    pub id: &'static str,
    pub label: &'static str,
    /// One character the TUI shows beside its sessions.
    pub glyph: Option<&'static str>,
    /// Its mark in the app: `apps/desktop/src/assets/agents/<icon>.svg`.
    pub icon: Option<&'static str>,
    pub integration: Option<Integration>,
    pub sessions: Option<&'static SessionSource>,
}

/// What `clove agents install` writes for one agent, all under one folder.
pub struct Integration {
    pub dir: fn(&Env) -> PathBuf,
    /// Whether the agent is here. `removing`: also when it went away, so a
    /// removal still finds clove's files.
    pub present: fn(env: &Env, dir: &Path, removing: bool) -> bool,
    /// In the order `clove agents status` lists them.
    pub files: &'static [Managed],
    /// What `clove hook <id>` prints.
    pub snippet: Option<Snippet>,
}

/// One thing clove writes for an agent, relative to its folder.
pub enum Managed {
    /// A skill, `skills/<name>/SKILL.md`. One other than clove's own is
    /// added on upgrade only when clove's is there (see `agent_update`).
    Skill {
        what: &'static str,
        name: &'static str,
        body: &'static str,
    },
    /// The instructions block, in `file`.
    Instructions {
        what: &'static str,
        file: &'static str,
        lookup: Option<Lookup>,
        /// Skips the block when false for the chosen path.
        when: Option<fn(&Env, &Path) -> bool>,
    },
    /// Command hooks in a JSON settings file (Claude Code's format).
    Hooks {
        what: &'static str,
        file: &'static str,
        hooks: &'static [Hook],
    },
    /// A whole file clove owns. `path` is `<folder>/<file>`: removal also
    /// takes out the folder when empty.
    File {
        what: &'static str,
        path: &'static str,
        body: &'static str,
    },
}

/// Agents that read the first context file found: the block goes in that
/// one (`file` when none exists), and blocks left in the others are listed
/// as `inactive` and taken out.
#[derive(Clone, Copy)]
pub struct Lookup {
    pub names: &'static [&'static str],
    pub inactive: &'static str,
}

#[derive(Debug, Clone, Copy)]
pub struct Hook {
    pub event: &'static str,
    pub command: &'static str,
}

pub struct Snippet {
    pub body: fn() -> String,
    /// Where it goes, for the person reading it.
    pub hint: &'static str,
}

/// Claude Code's: worktrees become clones, and PR attention reaches the
/// session on each prompt and tool call.
const CLAUDE_HOOKS: &[Hook] = &[
    Hook {
        event: "WorktreeCreate",
        command: HOOK_CREATE,
    },
    Hook {
        event: "WorktreeRemove",
        command: HOOK_REMOVE,
    },
    Hook {
        event: "UserPromptSubmit",
        command: HOOK_ATTENTION,
    },
    Hook {
        event: "PostToolUse",
        command: HOOK_ATTENTION,
    },
];

/// Every coding agent clove knows. Add one here; CONTRIBUTING.md lists the
/// other files a new agent touches.
pub static AGENTS: &[Agent] = &[
    Agent {
        id: "claude",
        label: "Claude Code",
        glyph: Some("✻"),
        icon: Some("claude"),
        integration: Some(Integration {
            dir: |env| env.home.join(".claude"),
            present: |_, dir, _| dir.is_dir(),
            files: &[
                Managed::Skill {
                    what: "Claude Code skill",
                    name: "clove",
                    body: SKILL,
                },
                Managed::Skill {
                    what: "Claude Code tune skill",
                    name: "clove-tune",
                    body: TUNE_SKILL,
                },
                Managed::Instructions {
                    what: "Claude Code instructions",
                    file: "CLAUDE.md",
                    lookup: None,
                    when: None,
                },
                Managed::Hooks {
                    what: "Claude Code hooks",
                    file: "settings.json",
                    hooks: CLAUDE_HOOKS,
                },
            ],
            snippet: Some(Snippet {
                body: || hooks_snippet(CLAUDE_HOOKS),
                hint: "merge into ~/.claude/settings.json (or .claude/settings.json in a repo); \
                       `claude --worktree <name>` and subagent worktrees then become clove clones, \
                       and the session hears when its clone's PR needs attention",
            }),
        }),
        sessions: Some(&crate::sessions::claude::SOURCE),
    },
    Agent {
        id: "codex",
        label: "Codex",
        glyph: Some("◎"),
        icon: Some("codex"),
        integration: Some(Integration {
            dir: |env| env.home.join(".codex"),
            present: |_, dir, _| dir.is_dir(),
            files: &[Managed::Instructions {
                what: "Codex instructions",
                file: "AGENTS.md",
                lookup: None,
                when: None,
            }],
            snippet: None,
        }),
        sessions: Some(&crate::sessions::codex::SOURCE),
    },
    Agent {
        id: "opencode",
        label: "OpenCode",
        glyph: None,
        icon: None,
        integration: Some(Integration {
            dir: |env| {
                env.opencode_config_dir.clone().unwrap_or_else(|| {
                    env.xdg_config_home
                        .clone()
                        .unwrap_or_else(|| env.home.join(".config"))
                        .join("opencode")
                })
            },
            // Only install for V2. Removal still works if OpenCode was removed or downgraded.
            present: |env, dir, removing| env.has_opencode_v2 || (removing && dir.is_dir()),
            files: &[
                Managed::Skill {
                    what: "OpenCode skill",
                    name: "clove",
                    body: SKILL,
                },
                Managed::Skill {
                    what: "OpenCode tune skill",
                    name: "clove-tune",
                    body: TUNE_SKILL,
                },
                Managed::Instructions {
                    what: "OpenCode instructions",
                    file: "AGENTS.md",
                    lookup: None,
                    // OpenCode falls back to Claude's instructions when it has none.
                    when: Some(|env, path| {
                        let claude = env.home.join(".claude");
                        path.exists()
                            || env.opencode_disable_claude_prompt
                            || (!claude.is_dir() && !claude.join("CLAUDE.md").exists())
                    }),
                },
                Managed::File {
                    what: "OpenCode plugin",
                    path: "plugins/clove.js",
                    body: OPENCODE_PLUGIN,
                },
            ],
            snippet: Some(Snippet {
                body: || OPENCODE_PLUGIN.to_string(),
                hint: "save to ~/.config/opencode/plugins/clove.js (or .opencode/plugins/clove.js in a repo), \
                       or run `clove agents install`",
            }),
        }),
        sessions: None,
    },
    Agent {
        id: "pi",
        label: "pi",
        glyph: Some("π"),
        icon: Some("pi"),
        integration: Some(Integration {
            dir: |env| {
                env.pi_agent_dir
                    .clone()
                    .unwrap_or_else(|| env.home.join(".pi/agent"))
            },
            present: |env, dir, _| dir.is_dir() || env.home.join(".pi").is_dir(),
            files: &[
                Managed::Skill {
                    what: "Pi skill",
                    name: "clove",
                    body: SKILL,
                },
                Managed::Skill {
                    what: "Pi tune skill",
                    name: "clove-tune",
                    body: TUNE_SKILL,
                },
                Managed::Instructions {
                    what: "Pi instructions",
                    file: "AGENTS.md",
                    lookup: Some(Lookup {
                        names: &[
                            "AGENTS.override.md",
                            "AGENTS.md",
                            "AGENTS.MD",
                            "CLAUDE.md",
                            "CLAUDE.MD",
                        ],
                        inactive: "Pi inactive instructions",
                    }),
                    when: None,
                },
                Managed::File {
                    what: "Pi extension",
                    path: "extensions/clove.js",
                    body: PI_EXTENSION,
                },
            ],
            snippet: Some(Snippet {
                body: || PI_EXTENSION.to_string(),
                hint: "save to ~/.pi/agent/extensions/clove.js (or .pi/extensions/clove.js in a repo), \
                       or run `clove agents install`",
            }),
        }),
        sessions: Some(&crate::sessions::pi::SOURCE),
    },
    Agent {
        id: "agy",
        label: "Antigravity",
        glyph: Some("▲"),
        icon: Some("agy"),
        integration: None,
        sessions: Some(&crate::sessions::agy::SOURCE),
    },
];

pub fn agent(id: &str) -> Option<&'static Agent> {
    AGENTS.iter().find(|a| a.id == id)
}

/// What `clove hook <id>` prints, and where it goes.
pub fn snippet(id: &str) -> Option<(String, &'static str)> {
    let s = agent(id)?.integration.as_ref()?.snippet.as_ref()?;
    Some(((s.body)(), s.hint))
}

/// Hooks as a settings block to merge by hand, one line per hook.
fn hooks_snippet(hooks: &[Hook]) -> String {
    let mut events: Vec<(&str, Vec<&str>)> = vec![];
    for h in hooks {
        match events.iter_mut().find(|(e, _)| *e == h.event) {
            Some((_, cmds)) => cmds.push(h.command),
            None => events.push((h.event, vec![h.command])),
        }
    }
    let events: Vec<String> = events
        .iter()
        .map(|(event, cmds)| {
            let groups: Vec<String> = cmds
                .iter()
                .map(|c| {
                    format!("      {{ \"hooks\": [{{ \"type\": \"command\", \"command\": \"{c}\" }}] }}")
                })
                .collect();
            format!("    \"{event}\": [\n{}\n    ]", groups.join(",\n"))
        })
        .collect();
    format!("{{\n  \"hooks\": {{\n{}\n  }}\n}}\n", events.join(",\n"))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Installed,
    /// Needs attention: older, conflicting, or no longer in use.
    Outdated,
    Missing,
    /// A symlinked instructions or settings file without clove's part:
    /// clove doesn't write through links, so install leaves it to you.
    Symlink,
}

/// One place agents read clove's instructions from.
#[derive(Debug, Clone, Serialize)]
pub struct Target {
    pub what: &'static str,
    pub path: PathBuf,
    pub state: State,
    /// Set when `state` is `Symlink`: what to do by hand.
    #[serde(skip)]
    pub link: Option<Link>,
}

/// A symlinked target clove won't write through.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    /// Where the link points.
    pub to: PathBuf,
    /// What to do instead, in one line.
    pub fix: String,
    /// The text to add to `to` by hand, when there is one.
    pub paste: Option<String>,
}

impl Target {
    fn new(what: &'static str, path: PathBuf, kind: Kind) -> Self {
        let state = state(&path, kind);
        let link = (state == State::Symlink).then(|| link(&path, kind));
        Target {
            what,
            path,
            state,
            link,
        }
    }
}

fn is_symlink(path: &Path) -> bool {
    path.symlink_metadata().is_ok_and(|m| m.file_type().is_symlink())
}

fn link(path: &Path, kind: Kind) -> Link {
    // The file at the end of the chain is the one to edit.
    let to = std::fs::canonicalize(path).unwrap_or_else(|_| {
        let to = std::fs::read_link(path).unwrap_or_default();
        path.parent().map_or(to.clone(), |dir| dir.join(to))
    });
    let shown = crate::util::tilde(&to);
    let (fix, paste) = match kind {
        Kind::Hooks(_) => (
            format!(
                "merge the hooks `clove hook claude` prints into {shown}, or replace the link with a regular file"
            ),
            None,
        ),
        Kind::StaleBlock => (
            format!("take clove's block out of {shown} by hand, or replace the link with a regular file"),
            None,
        ),
        _ => (
            format!(
                "add clove's block to {shown} by hand (`clove agents status` prints it), or replace the link with a regular file"
            ),
            Some(format!("{BEGIN}\n{BLOCK}\n{END}\n")),
        ),
    };
    Link { to, fix, paste }
}

#[derive(Debug, Clone, Copy)]
enum Kind {
    Skill(&'static str),
    Block,
    StaleBlock,
    Hooks(&'static [Hook]),
    File(&'static str),
}

/// Where agents keep their files, from the environment.
#[derive(Debug, Clone)]
pub struct Env {
    pub home: PathBuf,
    pub xdg_config_home: Option<PathBuf>,
    pub opencode_config_dir: Option<PathBuf>,
    pub opencode_disable_claude_prompt: bool,
    pub pi_agent_dir: Option<PathBuf>,
    pub opencode_on_path: bool,
    pub has_opencode_v2: bool,
}

impl Env {
    fn from_env(mode: OpencodeProbeMode) -> Result<Self> {
        let var = |name| {
            std::env::var_os(name)
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
        };
        let path = std::env::var_os("PATH").unwrap_or_default();
        let env = Self {
            xdg_config_home: var("XDG_CONFIG_HOME"),
            opencode_config_dir: var("OPENCODE_CONFIG_DIR"),
            opencode_disable_claude_prompt: [
                "OPENCODE_DISABLE_CLAUDE_CODE",
                "OPENCODE_DISABLE_CLAUDE_CODE_PROMPT",
            ]
            .iter()
            .any(|name| std::env::var(name).is_ok_and(|v| v == "1" || v.eq_ignore_ascii_case("true"))),
            pi_agent_dir: var("PI_CODING_AGENT_DIR"),
            ..Self::for_home(&home()?)
        };
        Ok(env.with_opencode_probe(mode, &path))
    }

    fn with_opencode_probe(mut self, mode: OpencodeProbeMode, path: &OsStr) -> Self {
        if mode != OpencodeProbeMode::Skip
            && let Some(bin) = find_on_path(path, "opencode")
        {
            self.opencode_on_path = true;
            self.has_opencode_v2 = opencode_v2_cached(
                bin,
                path,
                &crate::state_home().join("opencode-probe.json"),
                crate::util::now_unix(),
                mode,
            );
        }
        self
    }

    pub(crate) fn for_home(home: &Path) -> Self {
        Self {
            home: home.to_path_buf(),
            xdg_config_home: None,
            opencode_config_dir: None,
            opencode_disable_claude_prompt: false,
            pi_agent_dir: None,
            opencode_on_path: false,
            has_opencode_v2: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OpencodeProbeMode {
    Skip,
    Cached,
    Refresh,
}

fn find_on_path(path: &OsStr, name: &str) -> Option<PathBuf> {
    if path.is_empty() {
        return None;
    }
    let bin = std::env::split_paths(path)
        .map(|dir| dir.join(name))
        .find(|bin| {
            if !bin.metadata().is_ok_and(|meta| meta.is_file()) {
                return false;
            }
            let Ok(cpath) = CString::new(bin.as_os_str().as_bytes()) else {
                return false;
            };
            // SAFETY: cpath is a live, NUL-terminated CString for the duration of the call.
            unsafe { libc::access(cpath.as_ptr(), libc::X_OK) == 0 }
        })?;
    // A bare name from an empty PATH entry would otherwise trigger a second PATH search.
    std::path::absolute(bin).ok()
}

#[derive(Deserialize, Serialize, PartialEq, Eq)]
struct BinaryStamp {
    path: PathBuf,
    mtime_secs: u64,
    mtime_nanos: u32,
    len: u64,
}

impl BinaryStamp {
    fn read(path: &Path) -> Option<Self> {
        let meta = std::fs::metadata(path).ok()?;
        let mtime = meta.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
        Some(Self {
            path: path.to_path_buf(),
            mtime_secs: mtime.as_secs(),
            mtime_nanos: mtime.subsec_nanos(),
            len: meta.len(),
        })
    }
}

#[derive(Deserialize, Serialize)]
struct OpencodeProbe {
    stamp: BinaryStamp,
    checked_at: u64,
    is_v2: bool,
}

impl OpencodeProbe {
    fn is_fresh(&self, stamp: &BinaryStamp, now: u64) -> bool {
        &self.stamp == stamp
            && self.checked_at != 0
            && now >= self.checked_at
            && now - self.checked_at < OPENCODE_PROBE_TTL_SECS
    }
}

const OPENCODE_PROBE_TTL_SECS: u64 = 3600;
static OPENCODE_PROBE_CACHE: LazyLock<Mutex<Option<(PathBuf, OpencodeProbe)>>> =
    LazyLock::new(Default::default);

fn opencode_v2_cached(
    bin: PathBuf,
    path: &OsStr,
    cache_path: &Path,
    now: u64,
    mode: OpencodeProbeMode,
) -> bool {
    let resolved = bin.canonicalize().unwrap_or_else(|_| bin.clone());
    let Some(stamp) = BinaryStamp::read(&resolved) else {
        return opencode_v2(&bin, path);
    };
    // Serialize cache misses so simultaneous status calls don't start duplicate probes.
    let mut memory = OPENCODE_PROBE_CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if mode == OpencodeProbeMode::Cached {
        let cached = memory
            .as_ref()
            .filter(|(key, probe)| key == cache_path && probe.is_fresh(&stamp, now))
            .map(|(_, probe)| probe);
        // Another clove process may have refreshed the probe while this one was running.
        if let Some(probe) = std::fs::read(cache_path)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<OpencodeProbe>(&bytes).ok())
            .filter(|probe| {
                probe.is_fresh(&stamp, now)
                    && cached.is_none_or(|cached| probe.checked_at > cached.checked_at)
            })
        {
            let is_v2 = probe.is_v2;
            *memory = Some((cache_path.to_path_buf(), probe));
            return is_v2;
        }
        if let Some(probe) = cached {
            return probe.is_v2;
        }
    }
    let is_v2 = opencode_v2(&bin, path);
    let probe = OpencodeProbe {
        stamp,
        checked_at: now,
        is_v2,
    };
    if let Ok(json) = serde_json::to_string(&probe) {
        let _ = write(cache_path, &json);
    }
    *memory = Some((cache_path.to_path_buf(), probe));
    is_v2
}

fn opencode_v2(bin: &Path, path: &OsStr) -> bool {
    opencode_version(bin, path).is_some_and(|output| {
        // Current releases print "opencode v2.x.y"; also accept a bare version.
        let version = output.trim();
        let version = version.strip_prefix("opencode ").unwrap_or(version);
        let version = version.strip_prefix('v').unwrap_or(version);
        version.strip_prefix("2.").is_some_and(|rest| {
            rest.split_once('.').is_some_and(|(minor, patch)| {
                [minor, patch]
                    .iter()
                    .all(|num| !num.is_empty() && num.bytes().all(|byte| byte.is_ascii_digit()))
            })
        })
    })
}

fn opencode_version(bin: &Path, path: &OsStr) -> Option<String> {
    use std::fs::File;
    use std::io::Read;
    use std::process::Stdio;
    use std::time::{Duration, Instant};

    // Even --version can initialize OpenCode's user directories. Keep the
    // probe's files private and bound its wait so other agents can still install.
    let probe = tempfile::tempdir().ok()?;
    let stdout = probe.path().join("version");
    let mut child = crate::util::command(bin)
        .env("PATH", path)
        .env("XDG_CONFIG_HOME", probe.path())
        .env("XDG_CACHE_HOME", probe.path())
        .env("XDG_DATA_HOME", probe.path())
        .env("XDG_STATE_HOME", probe.path())
        .env("TMPDIR", probe.path())
        .env_remove("OPENCODE_CONFIG_DIR")
        .arg("--version")
        .stdin(Stdio::null())
        .stdout(File::create(&stdout).ok()?)
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => {
                let version = std::io::read_to_string(File::open(stdout).ok()?.take(128)).ok()?;
                return (version.len() < 128).then_some(version);
            }
            Ok(Some(_)) => return None,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(10)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
}

fn targets(env: &Env, removing: bool) -> Vec<(&'static str, PathBuf, Kind)> {
    let mut v = vec![];
    for i in AGENTS.iter().filter_map(|a| a.integration.as_ref()) {
        let dir = (i.dir)(env);
        if !(i.present)(env, &dir, removing) {
            continue;
        }
        for m in i.files {
            match *m {
                Managed::Skill { what, name, body } => v.push((
                    what,
                    dir.join("skills").join(name).join("SKILL.md"),
                    Kind::Skill(body),
                )),
                Managed::Instructions {
                    what,
                    file,
                    lookup,
                    when,
                } => {
                    let candidates: Vec<PathBuf> = lookup
                        .map_or(&[][..], |l| l.names)
                        .iter()
                        .map(|n| dir.join(n))
                        .collect();
                    let path = candidates
                        .iter()
                        .find(|p| p.is_file())
                        .cloned()
                        .unwrap_or_else(|| dir.join(file));
                    if when.is_some_and(|when| !when(env, &path)) {
                        continue;
                    }
                    let mut seen: std::collections::HashSet<_> = path.canonicalize().into_iter().collect();
                    v.push((what, path, Kind::Block));
                    let Some(lookup) = lookup else { continue };
                    for path in candidates {
                        if path.is_file()
                            && block_of(&read(&path)).is_some()
                            && path.canonicalize().is_ok_and(|p| seen.insert(p))
                        {
                            v.push((lookup.inactive, path, Kind::StaleBlock));
                        }
                    }
                }
                Managed::Hooks { what, file, hooks } => v.push((what, dir.join(file), Kind::Hooks(hooks))),
                Managed::File { what, path, body } => v.push((what, dir.join(path), Kind::File(body))),
            }
        }
    }
    v
}

pub fn home() -> Result<PathBuf> {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .context("HOME is not set")
}

/// Where each agent stands; empty when no supported agent is installed.
pub fn status_in(home: &Path) -> Vec<Target> {
    status_with(&Env::for_home(home))
}

fn status_with(env: &Env) -> Vec<Target> {
    targets(env, false)
        .into_iter()
        .map(|(what, path, kind)| Target::new(what, path, kind))
        .collect()
}

pub fn status() -> Result<Vec<Target>> {
    Ok(status_with(&Env::from_env(OpencodeProbeMode::Cached)?))
}

pub(crate) fn current_env() -> Result<Env> {
    Env::from_env(OpencodeProbeMode::Cached)
}

/// Each target with a hash of clove's part of it, to tell later whether
/// anyone changed it since clove wrote it.
pub(crate) fn fingerprinted(env: &Env) -> Vec<(Target, String)> {
    targets(env, false)
        .into_iter()
        .map(|(what, path, kind)| {
            let print = fingerprint(&path, kind);
            (Target::new(what, path, kind), print)
        })
        .collect()
}

/// Skills other than clove's own, each with the path of clove's skill for
/// the same agent: an upgrade adds one only where clove's is installed.
pub(crate) fn extra_skills(env: &Env) -> Vec<(PathBuf, PathBuf)> {
    let all = targets(env, false);
    all.iter()
        .filter(|(_, p, k)| matches!(k, Kind::Skill(b) if *b != SKILL) && p.parent().is_some())
        .filter_map(|(_, p, _)| {
            let skills = p.parent()?.parent()?;
            let main = skills.join("clove/SKILL.md");
            all.iter().any(|(_, m, _)| *m == main).then(|| (p.clone(), main))
        })
        .collect()
}

fn fingerprint(path: &Path, kind: Kind) -> String {
    use sha2::{Digest, Sha256};
    let owned = match kind {
        Kind::Skill(_) | Kind::File(_) => std::fs::read(path).unwrap_or_default(),
        Kind::Block | Kind::StaleBlock => block_of(&read(path)).unwrap_or_default().as_bytes().to_vec(),
        Kind::Hooks(_) => {
            let v: serde_json::Value = serde_json::from_str(&read(path)).unwrap_or_default();
            let mut lines: Vec<String> = v["hooks"]
                .as_object()
                .into_iter()
                .flatten()
                .flat_map(|(event, groups)| {
                    groups
                        .as_array()
                        .into_iter()
                        .flatten()
                        .flat_map(|g| g["hooks"].as_array().into_iter().flatten())
                        .filter_map(|h| h["command"].as_str())
                        .filter(|c| c.starts_with("clove "))
                        .map(move |c| format!("{event} {c}"))
                })
                .collect();
            lines.sort();
            lines.join("\n").into_bytes()
        }
    };
    Sha256::digest(owned)[..12]
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Overall: installed only when every target is. `Symlink` when the rest
/// is installed and only links clove won't write through are left.
pub fn summary(ts: &[Target]) -> State {
    let rest: Vec<State> = ts
        .iter()
        .map(|t| t.state)
        .filter(|s| *s != State::Symlink)
        .collect();
    if ts.is_empty() || (!rest.is_empty() && rest.iter().all(|s| *s == State::Missing)) {
        State::Missing
    } else if rest.iter().all(|s| *s == State::Installed) {
        if rest.len() == ts.len() {
            State::Installed
        } else {
            State::Symlink
        }
    } else {
        State::Outdated
    }
}

fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_default()
}

fn read_existing(path: &Path) -> Result<Option<String>> {
    if existing(path, path.symlink_metadata())?.is_none() {
        return Ok(None);
    }
    std::fs::read_to_string(path)
        .map(Some)
        .with_context(|| format!("read {}", path.display()))
}

fn existing<T>(path: &Path, result: std::io::Result<T>) -> Result<Option<T>> {
    match result {
        Ok(contents) => Ok(Some(contents)),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e).with_context(|| format!("read {}", path.display())),
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum WholeFile {
    Missing,
    Current,
    OwnedOld,
    Foreign,
}

impl WholeFile {
    fn state(self) -> State {
        match self {
            Self::Missing => State::Missing,
            Self::Current => State::Installed,
            Self::OwnedOld | Self::Foreign => State::Outdated,
        }
    }
}

const MANAGED_FILE_PREFIX: &[u8] = b"// Managed by clove ";

fn is_managed_file(bytes: &[u8], body: &str) -> bool {
    bytes == body.as_bytes() || bytes.starts_with(MANAGED_FILE_PREFIX)
}

fn is_managed_skill(text: &str) -> bool {
    text == SKILL || text == LEGACY_SKILL || text.lines().any(|line| line.trim() == SKILL_MARKER)
}

fn whole_file(path: &Path, kind: Kind) -> Result<WholeFile> {
    let Some(meta) = existing(path, path.symlink_metadata())? else {
        return Ok(WholeFile::Missing);
    };
    // Don't follow or replace a symlink, directory, or other user-owned path.
    if !meta.is_file() {
        return Ok(WholeFile::Foreign);
    }
    let Some(bytes) = existing(path, std::fs::read(path))? else {
        return Ok(WholeFile::Missing);
    };
    let (current, managed) = match kind {
        Kind::Skill(body) => {
            std::str::from_utf8(&bytes).map_or((false, false), |s| (s == body, is_managed_skill(s)))
        }
        Kind::File(body) => (bytes == body.as_bytes(), is_managed_file(&bytes, body)),
        _ => unreachable!(),
    };
    Ok(match (current, managed) {
        (true, _) => WholeFile::Current,
        (false, true) => WholeFile::OwnedOld,
        (false, false) => WholeFile::Foreign,
    })
}

fn block_state(text: &str, kind: Kind) -> State {
    match block_of(text) {
        None => State::Missing,
        Some(b) if b == BLOCK && matches!(kind, Kind::Block) => State::Installed,
        Some(_) => State::Outdated,
    }
}

fn hooks_state(v: &serde_json::Value, hooks: &[Hook]) -> State {
    let found = hooks.iter().filter(|h| has_hook(v, h.event, h.command)).count();
    match found {
        0 => State::Missing,
        n if n == hooks.len() => State::Installed,
        _ => State::Outdated,
    }
}

fn state(path: &Path, kind: Kind) -> State {
    if is_symlink(path) {
        // Read through the link: clove's part may have been added by hand.
        return match kind {
            Kind::Skill(_) | Kind::File(_) => State::Outdated,
            _ => match state_of(path, kind) {
                State::Installed => State::Installed,
                _ => State::Symlink,
            },
        };
    }
    state_of(path, kind)
}

fn state_of(path: &Path, kind: Kind) -> State {
    match kind {
        Kind::Skill(_) | Kind::File(_) => whole_file(path, kind).map_or(State::Outdated, WholeFile::state),
        Kind::Block | Kind::StaleBlock => block_state(&read(path), kind),
        Kind::Hooks(hooks) => {
            let v: serde_json::Value = serde_json::from_str(&read(path)).unwrap_or_default();
            hooks_state(&v, hooks)
        }
    }
}

/// The text between the markers, if any.
fn block_of(s: &str) -> Option<&str> {
    let start = s.find(BEGIN)? + BEGIN.len();
    let end = start + s[start..].find(END)?;
    Some(s[start..end].trim_matches('\n'))
}

/// `s` with the block set to `body`, or taken out when `None`. The rest of
/// the file stays as it was.
fn with_block(s: &str, body: Option<&str>) -> String {
    let span = s.find(BEGIN).and_then(|a| {
        let e = a + s[a..].find(END)? + END.len();
        Some((a, e))
    });
    let new = body.map(|b| format!("{BEGIN}\n{b}\n{END}"));
    match (span, new) {
        (Some((a, e)), Some(n)) => format!("{}{n}{}", &s[..a], &s[e..]),
        (Some((a, e)), None) => {
            let before = s[..a].trim_end_matches('\n');
            let after = s[e..].trim_start_matches('\n');
            match (before.is_empty(), after.is_empty()) {
                (true, _) => after.to_string(),
                (false, true) => format!("{before}\n"),
                (false, false) => format!("{before}\n\n{after}"),
            }
        }
        (None, Some(n)) if s.trim().is_empty() => format!("{n}\n"),
        (None, Some(n)) => format!("{}\n\n{n}\n", s.trim_end_matches('\n')),
        (None, None) => s.to_string(),
    }
}

fn has_hook(v: &serde_json::Value, event: &str, cmd: &str) -> bool {
    v["hooks"][event].as_array().is_some_and(|groups| {
        groups.iter().any(|g| {
            g["hooks"]
                .as_array()
                .is_some_and(|hs| hs.iter().any(|h| h["command"].as_str() == Some(cmd)))
        })
    })
}

/// Settings with clove's hooks added (or taken out), other hooks
/// and keys untouched.
fn with_hooks(mut v: serde_json::Value, hooks: &[Hook], on: bool) -> serde_json::Value {
    if !v.is_object() {
        v = serde_json::json!({});
    }
    for &Hook { event, command: cmd } in hooks {
        if on {
            if has_hook(&v, event, cmd) {
                continue;
            }
            if !v["hooks"].is_object() {
                v["hooks"] = serde_json::json!({});
            }
            if !v["hooks"][event].is_array() {
                v["hooks"][event] = serde_json::json!([]);
            }
            if let Some(a) = v["hooks"][event].as_array_mut() {
                a.push(serde_json::json!({ "hooks": [{ "type": "command", "command": cmd }] }));
            }
        } else if let Some(groups) = v["hooks"][event].as_array_mut() {
            for g in groups.iter_mut() {
                if let Some(hs) = g["hooks"].as_array_mut() {
                    hs.retain(|h| h["command"].as_str() != Some(cmd));
                }
            }
            groups.retain(|g| g["hooks"].as_array().is_none_or(|hs| !hs.is_empty()));
            if groups.is_empty()
                && let Some(m) = v["hooks"].as_object_mut()
            {
                m.remove(event);
            }
        }
    }
    if v["hooks"].as_object().is_some_and(|m| m.is_empty())
        && let Some(m) = v.as_object_mut()
    {
        m.remove("hooks");
    }
    v
}

fn write(path: &Path, body: &str) -> Result<()> {
    use std::os::unix::fs::MetadataExt;
    let parent = path.parent().context("agent file has no parent")?;
    std::fs::create_dir_all(parent)?;
    // A rename would leave a hard link's other names on the old contents.
    if path
        .symlink_metadata()
        .is_ok_and(|m| m.is_file() && m.nlink() > 1)
    {
        return std::fs::write(path, body).with_context(|| format!("write {}", path.display()));
    }
    crate::util::write_atomic_mode(path, body.as_bytes(), 0o600)
}

/// Writes or takes out every target. Returns what changed.
pub fn apply_in(home: &Path, on: bool) -> Result<Vec<Target>> {
    Ok(apply_with(&Env::for_home(home), on)?.changed)
}

#[derive(Debug, Default)]
struct ApplyOutcome {
    changed: Vec<Target>,
    skipped: Vec<Target>,
}

fn apply_with(env: &Env, on: bool) -> Result<ApplyOutcome> {
    apply_only(env, on, &|_| true)
}

/// Installs the targets `keep` picks, as `clove agents install` would.
pub(crate) fn install_only(env: &Env, keep: &dyn Fn(&Path) -> bool) -> Result<Vec<Target>> {
    Ok(apply_only(env, true, keep)?.changed)
}

fn apply_only(env: &Env, on: bool, keep: &dyn Fn(&Path) -> bool) -> Result<ApplyOutcome> {
    let unchanged = |on, before| (on && before == State::Installed) || (!on && before == State::Missing);
    let mut outcome = ApplyOutcome::default();
    for (what, path, kind) in targets(env, !on).into_iter().filter(|(_, p, _)| keep(p)) {
        if !matches!(kind, Kind::Skill(_) | Kind::File(_)) && is_symlink(&path) {
            // Never write through or replace a link; say so on install.
            let t = Target::new(what, path, kind);
            if on && t.state != State::Installed {
                outcome.skipped.push(t);
            }
            continue;
        }
        // Inactive Pi context files should not retain (or gain) our block.
        let on = on && !matches!(kind, Kind::StaleBlock);
        match kind {
            Kind::Skill(_) | Kind::File(_) => {
                let file = whole_file(&path, kind)?;
                if file == WholeFile::Foreign {
                    if on {
                        outcome.skipped.push(Target {
                            what,
                            path,
                            state: State::Outdated,
                            link: None,
                        });
                    }
                    continue;
                }
                if unchanged(on, file.state()) {
                    continue;
                }
                let (body, folders) = match kind {
                    Kind::File(body) => (body, 1),
                    Kind::Skill(body) => (body, 2),
                    _ => unreachable!(),
                };
                if on {
                    write(&path, body)?;
                } else {
                    std::fs::remove_file(&path).with_context(|| format!("remove {}", path.display()))?;
                    for d in path.ancestors().skip(1).take(folders) {
                        let _ = std::fs::remove_dir(d);
                    }
                }
            }
            Kind::Block | Kind::StaleBlock => {
                let text = read_existing(&path)?.unwrap_or_default();
                if unchanged(on, block_state(&text, kind)) {
                    continue;
                }
                let s = with_block(&text, on.then_some(BLOCK));
                if s.is_empty() && !on {
                    std::fs::remove_file(&path)?;
                } else {
                    write(&path, &s)?;
                }
            }
            Kind::Hooks(hooks) => {
                let text = read_existing(&path)?.unwrap_or_default();
                let v: serde_json::Value = if text.trim().is_empty() {
                    serde_json::json!({})
                } else {
                    serde_json::from_str(&text)
                        .with_context(|| format!("{} is not valid JSON; fix it first", path.display()))?
                };
                if unchanged(on, hooks_state(&v, hooks)) {
                    continue;
                }
                if !text.is_empty() {
                    // One copy of what was there before clove touched it.
                    let backup = path.with_extension("json.before-clove");
                    if !backup.exists() {
                        std::fs::copy(&path, &backup)?;
                    }
                }
                let out = serde_json::to_string_pretty(&with_hooks(v, hooks, on))? + "\n";
                write(&path, &out)?;
            }
        }
        outcome.changed.push(Target::new(what, path, kind));
    }
    Ok(outcome)
}

impl InstallReport {
    /// Skipped files that clove didn't write, and symlinks it won't write through.
    pub fn skipped_counts(&self) -> (usize, usize) {
        let links = self.skipped.iter().filter(|t| t.link.is_some()).count();
        (self.skipped.len() - links, links)
    }
}

pub fn install() -> Result<Vec<Target>> {
    Ok(install_with_report()?.changed)
}

#[derive(Debug, Clone, Serialize)]
pub struct InstallReport {
    pub changed: Vec<Target>,
    /// Existing files left untouched because clove does not own them.
    pub skipped: Vec<Target>,
    /// There are supported agents even if their integrations were already up to date.
    pub has_targets: bool,
    /// An executable was found, but it did not report a supported version.
    pub opencode_skipped: bool,
}

/// `CLOVE_NO_AGENT_HOOKS=1`: leave every agent's files alone (dev and demo runs).
pub fn hooks_disabled() -> bool {
    crate::util::env_flag("CLOVE_NO_AGENT_HOOKS")
}

pub fn install_with_report() -> Result<InstallReport> {
    if hooks_disabled() {
        eprintln!("clove: CLOVE_NO_AGENT_HOOKS is set, skipping agent install");
        return Ok(InstallReport {
            changed: vec![],
            skipped: vec![],
            has_targets: false,
            opencode_skipped: false,
        });
    }
    let env = Env::from_env(OpencodeProbeMode::Refresh)?;
    let _lock = crate::agent_update::lock();
    let report = install_report_with(&env)?;
    crate::agent_update::record(&env);
    Ok(report)
}

fn install_report_with(env: &Env) -> Result<InstallReport> {
    let ApplyOutcome { changed, skipped } = apply_with(env, true)?;
    Ok(InstallReport {
        has_targets: !changed.is_empty() || !skipped.is_empty() || !targets(env, false).is_empty(),
        changed,
        skipped,
        opencode_skipped: env.opencode_on_path && !env.has_opencode_v2,
    })
}

pub fn remove() -> Result<Vec<Target>> {
    if hooks_disabled() {
        eprintln!("clove: CLOVE_NO_AGENT_HOOKS is set, skipping agent removal");
        return Ok(vec![]);
    }
    let env = Env::from_env(OpencodeProbeMode::Skip)?;
    let _lock = crate::agent_update::lock();
    let changed = apply_with(&env, false)?.changed;
    crate::agent_update::record(&env);
    Ok(changed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::{MetadataExt, PermissionsExt};

    fn home_with(dirs: &[&str]) -> tempfile::TempDir {
        let t = tempfile::tempdir().unwrap();
        for d in dirs {
            std::fs::create_dir_all(t.path().join(d)).unwrap();
        }
        t
    }

    fn write_executable(path: &Path, script: &str) {
        std::fs::write(path, script).unwrap();
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    #[test]
    fn only_agents_that_exist_are_targets() {
        let h = home_with(&[]);
        assert!(status_in(h.path()).is_empty());
        let h = home_with(&[".codex"]);
        let s = status_in(h.path());
        assert_eq!(s.len(), 1);
        assert_eq!(s[0].what, "Codex instructions");
    }

    #[test]
    fn executable_detection_ignores_directories_and_non_executable_files() {
        let h = home_with(&["first/opencode", "second"]);
        let second = h.path().join("second");
        let path = std::env::join_paths([h.path().join("first"), second.clone()]).unwrap();
        let bin = second.join("opencode");
        std::fs::write(&bin, "test").unwrap();
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert_eq!(find_on_path(&path, "opencode"), None);
        // The owner cannot use "other" permissions; root is exempt.
        if bin.metadata().unwrap().uid() != 0 {
            std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o001)).unwrap();
            assert_eq!(find_on_path(&path, "opencode"), None);
        }
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(find_on_path(&path, "opencode"), Some(bin));
    }

    #[test]
    fn opencode_probe_caches_by_binary_stamp_and_expires() {
        use OpencodeProbeMode::{Cached, Refresh};

        let h = home_with(&["bin", "other-bin"]);
        let dir = h.path().join("bin");
        let other_dir = h.path().join("other-bin");
        let path = std::env::join_paths([&dir, &other_dir]).unwrap();
        let bin = dir.join("opencode");
        let calls = dir.join("calls");
        let cache = h.path().join("state/opencode-probe.json");
        let now = 100;
        let script = |version| {
            format!("#!/bin/sh\nprintf '.\\n' >> \"${{0%/*}}/calls\"\nprintf '%s\\n' '{version}'\n")
        };
        let probe = |path: &OsStr, now, mode| {
            opencode_v2_cached(find_on_path(path, "opencode").unwrap(), path, &cache, now, mode)
        };
        let count = || read(&calls).lines().count();

        write_executable(&bin, &script("1.18.29"));
        assert!(!probe(&path, now, Cached));
        assert_eq!(count(), 1);
        let disk = std::fs::read(&cache).unwrap();
        std::fs::remove_file(&cache).unwrap();
        assert!(!probe(&path, now, Cached), "memory hit without a disk cache");
        assert_eq!(count(), 1);

        std::fs::write(&cache, disk).unwrap();
        *OPENCODE_PROBE_CACHE.lock().unwrap() = None;
        assert!(!probe(&path, now, Cached), "disk hit with empty memory cache");
        assert_eq!(count(), 1);
        assert!(!probe(&path, now + 1, Refresh));
        assert_eq!(count(), 2);
        let updated: OpencodeProbe = serde_json::from_slice(&std::fs::read(&cache).unwrap()).unwrap();
        assert_eq!(updated.checked_at, now + 1);
        assert!(!probe(&path, now + 1, Cached));
        assert_eq!(count(), 2);

        let fresher_disk = OpencodeProbe {
            checked_at: now + 2,
            is_v2: true,
            ..updated
        };
        write(&cache, &serde_json::to_string(&fresher_disk).unwrap()).unwrap();
        assert!(probe(&path, now + 2, Cached), "newer disk data wins");
        assert_eq!(count(), 2);
        std::fs::remove_file(&cache).unwrap();
        assert!(probe(&path, now + 2, Cached), "memory kept the newer answer");
        assert_eq!(count(), 2);

        write_executable(&bin, &script("opencode v2.4.1"));
        assert!(probe(&path, now + 2, Cached), "replaced binary invalidates cache");
        assert_eq!(count(), 3);
        assert!(probe(&path, now + 1 + OPENCODE_PROBE_TTL_SECS, Cached));
        assert_eq!(count(), 3);
        assert!(probe(&path, now + 2 + OPENCODE_PROBE_TTL_SECS, Cached));
        assert_eq!(count(), 4, "TTL boundary triggers a probe");
        assert!(probe(&path, now, Cached));
        assert_eq!(count(), 5, "a clock that went backwards triggers a probe");

        write_executable(&other_dir.join("opencode"), &script("1.18.29"));
        let reordered = std::env::join_paths([&other_dir, &dir]).unwrap();
        assert!(!probe(&reordered, now, Cached), "PATH order invalidates cache");
        assert_eq!(read(&other_dir.join("calls")).lines().count(), 1);
        assert_eq!(count(), 5);
    }

    #[test]
    fn opencode_detection_respects_config_overrides_and_path() {
        let h = home_with(&[".config/opencode", "old-bin", "new-bin"]);
        let h = h.path();
        let mut env = Env::for_home(h);
        for (dir, version) in [("old-bin", "1.18.29"), ("new-bin", "opencode v2.4.1")] {
            let bin = h.join(dir).join("opencode");
            write_executable(&bin, &format!("#!/bin/sh\nprintf '%s\\n' '{version}'\n"));
        }
        let plugin = |e: &Env| {
            status_with(e)
                .into_iter()
                .find(|t| t.what == "OpenCode plugin")
                .map(|t| t.path)
        };
        assert_eq!(plugin(&env), None);
        let absent = install_report_with(&env).unwrap();
        assert!(!absent.has_targets);
        assert!(!absent.opencode_skipped);

        env.opencode_on_path = true;
        let path = h.join("new-bin");
        env.has_opencode_v2 = opencode_v2(&path.join("opencode"), path.as_os_str());
        assert_eq!(plugin(&env), Some(h.join(".config/opencode/plugins/clove.js")));
        env.xdg_config_home = Some(h.join("xdg"));
        assert_eq!(plugin(&env), Some(h.join("xdg/opencode/plugins/clove.js")));
        env.opencode_config_dir = Some(h.join("override"));
        assert_eq!(plugin(&env), Some(h.join("override/plugins/clove.js")));
        let installed = install_report_with(&env).unwrap();
        assert_eq!(installed.changed.len(), 4);
        assert!(installed.has_targets);
        assert!(!installed.opencode_skipped);

        let unchanged = install_report_with(&env).unwrap();
        assert!(unchanged.changed.is_empty());
        assert!(unchanged.has_targets);
        assert!(!unchanged.opencode_skipped);

        let path = std::env::join_paths([h.join("old-bin"), h.join("new-bin")]).unwrap();
        env.has_opencode_v2 = opencode_v2(&find_on_path(&path, "opencode").unwrap(), &path);
        assert_eq!(plugin(&env), None);
        assert_eq!(apply_with(&env, false).unwrap().changed.len(), 4);
        let skipped = install_report_with(&env).unwrap();
        assert!(skipped.changed.is_empty());
        assert!(!skipped.has_targets);
        assert!(skipped.opencode_skipped);

        // An existing config and even a conflicting plugin don't make V1 eligible.
        let plugin_path = h.join("override/plugins/clove.js");
        std::fs::create_dir_all(plugin_path.parent().unwrap()).unwrap();
        std::fs::write(&plugin_path, "// user plugin\n").unwrap();
        std::fs::create_dir_all(h.join(".pi/agent")).unwrap();
        let partial = install_report_with(&env).unwrap();
        assert_eq!(partial.changed.len(), 4);
        assert!(partial.has_targets);
        assert!(partial.opencode_skipped);
        assert_eq!(read(&plugin_path), "// user plugin\n");
        assert!(!h.join("override/AGENTS.md").exists());
        assert!(!h.join("override/skills").exists());
    }

    #[test]
    fn pi_detects_agent_dir_parent_and_override_but_not_path() {
        let h = home_with(&[".pi/agent", "override", "bin"]);
        let h = h.path();
        let mut env = Env::for_home(h);
        let extension = |e: &Env| {
            status_with(e)
                .into_iter()
                .find(|t| t.what == "Pi extension")
                .map(|t| t.path)
        };
        assert_eq!(extension(&env), Some(h.join(".pi/agent/extensions/clove.js")));
        std::fs::remove_dir(h.join(".pi/agent")).unwrap();
        assert_eq!(extension(&env), Some(h.join(".pi/agent/extensions/clove.js")));
        std::fs::remove_dir(h.join(".pi")).unwrap();
        env.pi_agent_dir = Some(h.join("override"));
        assert_eq!(extension(&env), Some(h.join("override/extensions/clove.js")));
        env.pi_agent_dir = Some(h.join("new"));
        assert_eq!(extension(&env), None);
        let path = h.join("bin");
        let bin = path.join("pi");
        write_executable(&bin, "#!/bin/sh\nexit 0\n");
        assert_eq!(find_on_path(path.as_os_str(), "pi"), Some(bin));
        let env = env.with_opencode_probe(OpencodeProbeMode::Cached, path.as_os_str());
        assert_eq!(extension(&env), None);
        assert!(!install_report_with(&env).unwrap().has_targets);
        assert!(!h.join("new").exists());
    }

    #[test]
    fn opencode_does_not_shadow_claude_instructions() {
        let h = home_with(&[".claude", ".config/opencode"]);
        let h = h.path();
        let mut env = Env::for_home(h);
        env.has_opencode_v2 = true;
        let instructions = h.join(".config/opencode/AGENTS.md");
        let claude = h.join(".claude/CLAUDE.md");

        assert!(!claude.exists());
        apply_with(&env, true).unwrap();
        assert_eq!(block_of(&read(&claude)), Some(BLOCK));
        assert!(!instructions.exists());

        apply_in(h, false).unwrap();
        std::fs::write(&claude, "# Claude\n").unwrap();
        apply_with(&env, true).unwrap();
        assert!(!instructions.exists());
        assert!(
            !status_with(&env)
                .iter()
                .any(|t| t.what == "OpenCode instructions")
        );
        env.opencode_disable_claude_prompt = true;
        apply_with(&env, true).unwrap();
        assert_eq!(block_of(&read(&instructions)), Some(BLOCK));

        std::fs::write(&instructions, "# OpenCode\n").unwrap();
        env.opencode_disable_claude_prompt = false;
        apply_with(&env, true).unwrap();
        assert_eq!(block_of(&read(&instructions)), Some(BLOCK));
        apply_in(h, false).unwrap();
        assert_eq!(read(&instructions), "# OpenCode\n");

        let h = home_with(&[".config/opencode"]);
        let h = h.path();
        let instructions = h.join(".config/opencode/AGENTS.md");
        assert!(!h.join(".claude").exists());
        env.home = h.to_path_buf();
        apply_with(&env, true).unwrap();
        assert_eq!(block_of(&read(&instructions)), Some(BLOCK));
    }

    #[test]
    fn pi_edits_the_first_context_file_without_shadowing_it() {
        let h = home_with(&[".pi/agent"]);
        let h = h.path();
        let pi = h.join(".pi/agent");
        let names = [
            "AGENTS.override.md",
            "AGENTS.md",
            "AGENTS.MD",
            "CLAUDE.md",
            "CLAUDE.MD",
        ];
        for (i, name) in names.iter().enumerate() {
            // Case-insensitive filesystems alias AGENTS.md/AGENTS.MD (and CLAUDE.md/CLAUDE.MD).
            for lower in &names[i + 1..] {
                if !lower.eq_ignore_ascii_case(name) {
                    std::fs::write(pi.join(lower), "# untouched\n").unwrap();
                }
            }
            let selected = pi.join(name);
            std::fs::write(&selected, "# mine\n").unwrap();
            let changed = apply_in(h, true).unwrap();
            let target = changed.iter().find(|t| t.what == "Pi instructions").unwrap();
            assert_eq!(
                target.path.canonicalize().unwrap(),
                selected.canonicalize().unwrap()
            );
            assert_eq!(block_of(&read(&selected)), Some(BLOCK));
            if !name.starts_with("AGENTS") {
                assert!(!pi.join("AGENTS.md").exists());
            }
            for lower in &names[i + 1..] {
                if !lower.eq_ignore_ascii_case(name) {
                    assert_eq!(read(&pi.join(lower)), "# untouched\n");
                }
            }
            apply_in(h, false).unwrap();
            assert_eq!(read(&selected), "# mine\n");
            for entry in std::fs::read_dir(&pi).unwrap() {
                std::fs::remove_file(entry.unwrap().path()).unwrap();
            }
        }
    }

    #[test]
    fn pi_reports_and_removes_blocks_in_inactive_context_files() {
        for install_again in [false, true] {
            let h = home_with(&[".pi/agent"]);
            let h = h.path();
            let primary = h.join(".pi/agent/AGENTS.override.md");
            let secondary = h.join(".pi/agent/AGENTS.md");
            std::fs::write(&secondary, "# Keep this\n").unwrap();
            apply_in(h, true).unwrap();
            std::fs::write(&primary, "# New context\n").unwrap();

            let inactive: Vec<_> = status_in(h)
                .into_iter()
                .filter(|t| t.what == "Pi inactive instructions")
                .collect();
            assert_eq!(inactive.len(), 1, "case aliases must not appear twice");
            assert_eq!(inactive[0].path, secondary);
            assert_eq!(inactive[0].state, State::Outdated);

            apply_in(h, install_again).unwrap();
            assert_eq!(read(&secondary), "# Keep this\n");
            assert_eq!(block_of(&read(&primary)), install_again.then_some(BLOCK));
            assert!(read(&primary).starts_with("# New context\n"));
        }
    }

    #[test]
    fn plugin_and_extension_install_update_and_remove() {
        let h = home_with(&[".config/opencode", ".pi/agent"]);
        let h = h.path();
        let mut env = Env::for_home(h);
        env.has_opencode_v2 = true;
        assert_eq!(summary(&status_with(&env)), State::Missing);
        assert_eq!(apply_with(&env, true).unwrap().changed.len(), 8);
        assert_eq!(summary(&status_with(&env)), State::Installed);
        assert!(apply_with(&env, true).unwrap().changed.is_empty());

        let plugins = [
            (h.join(".config/opencode/plugins/clove.js"), OPENCODE_PLUGIN),
            (h.join(".pi/agent/extensions/clove.js"), PI_EXTENSION),
        ];
        for (p, body) in &plugins {
            assert!(body.as_bytes().starts_with(MANAGED_FILE_PREFIX));
            assert_eq!(read(p), *body);
            for tool in ["clove_new", "clove_list", "clove_remove"] {
                assert!(
                    read(p).contains(&format!("name: \"{tool}\"")),
                    "{tool} in {}",
                    p.display()
                );
            }
            std::fs::write(p, [MANAGED_FILE_PREFIX, b"old version\n"].concat()).unwrap();
        }
        let outdated = status_with(&env)
            .into_iter()
            .filter(|t| t.state == State::Outdated)
            .count();
        assert_eq!(outdated, 2);
        assert_eq!(apply_with(&env, true).unwrap().changed.len(), 2);
        for (p, body) in &plugins {
            assert_eq!(read(p), *body);
        }
        assert_eq!(apply_in(h, false).unwrap().len(), 8);
        assert!(apply_in(h, false).unwrap().is_empty());
        assert_eq!(summary(&status_with(&env)), State::Missing);
        for (p, _) in &plugins {
            assert!(!p.parent().unwrap().exists());
        }
        for d in [".config/opencode/skills", ".pi/agent/skills"] {
            assert!(!h.join(d).exists());
        }
    }

    #[test]
    fn legacy_and_older_marked_skills_are_upgraded_and_removed() {
        for old in [LEGACY_SKILL, "# An older skill\n  <!-- clove:managed -->  \n"] {
            let h = home_with(&[".claude/skills/clove"]);
            let env = Env::for_home(h.path());
            let path = h.path().join(".claude/skills/clove/SKILL.md");
            std::fs::write(&path, old).unwrap();
            assert_eq!(state(&path, Kind::Skill(SKILL)), State::Outdated);
            let report = install_report_with(&env).unwrap();
            assert!(report.skipped.is_empty());
            assert!(
                report
                    .changed
                    .iter()
                    .any(|t| t.path == path && t.state == State::Installed)
            );
            assert_eq!(read(&path), SKILL);
            apply_with(&env, false).unwrap();
            assert!(!path.exists());

            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, old).unwrap();
            apply_with(&env, false).unwrap();
            assert!(!path.exists(), "a direct removal recognizes old ownership too");
        }
    }

    fn assert_skipped_install_then_remove(env: &Env, path: &Path, assert_untouched: impl Fn()) {
        let target_state = || {
            status_with(env)
                .into_iter()
                .find(|t| t.path == path)
                .unwrap()
                .state
        };
        assert_eq!(target_state(), State::Outdated);
        let report = install_report_with(env).unwrap();
        assert!(report.has_targets);
        assert_eq!(report.skipped.len(), 1);
        assert_eq!(report.skipped[0].path, path);
        assert_eq!(report.skipped[0].state, State::Outdated);
        let others = status_with(env).into_iter().filter(|t| t.path != path);
        assert_eq!(report.changed.len(), others.clone().count());
        assert!(report.changed.iter().any(|t| t.what == "Codex instructions"));
        for target in others {
            assert_eq!(target.state, State::Installed, "{}", target.path.display());
        }
        assert_untouched();
        assert_eq!(target_state(), State::Outdated);

        let unchanged = install_report_with(env).unwrap();
        assert!(unchanged.changed.is_empty());
        assert_eq!(unchanged.skipped[0].path, path);
        let removal = apply_with(env, false).unwrap();
        assert!(removal.skipped.is_empty());
        assert_eq!(removal.changed.len(), report.changed.len());
        assert_untouched();
        assert_eq!(target_state(), State::Outdated);
    }

    #[test]
    fn installer_never_touches_foreign_plugins_or_skills() {
        for (name, bytes) in [
            (".config/opencode/plugins/clove.js", &b"// my plugin\n"[..]),
            (".pi/agent/extensions/clove.js", b"// my extension\n"),
            (".config/opencode/plugins/clove.js", b""),
            (".pi/agent/extensions/clove.js", b""),
            (
                ".config/opencode/skills/clove/SKILL.md",
                b"---\nname: clove\n---\nMy skill says to run `clove guide`.\n",
            ),
            (".claude/skills/clove/SKILL.md", b""),
            (".claude/skills/clove/SKILL.md", b"non-UTF-8 skill: \xff\n"),
        ] {
            let h = home_with(&[".claude", ".codex", ".pi/agent", ".config/opencode"]);
            let mut env = Env::for_home(h.path());
            env.has_opencode_v2 = true;
            let p = h.path().join(name);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(&p, bytes).unwrap();
            assert_skipped_install_then_remove(&env, &p, || {
                assert_eq!(std::fs::read(&p).unwrap(), bytes, "{name}");
            });
        }
    }

    #[test]
    fn installer_never_touches_symlinked_plugins_or_skills() {
        for (name, body) in [
            (".config/opencode/plugins/clove.js", OPENCODE_PLUGIN),
            (".claude/skills/clove/SKILL.md", SKILL),
        ] {
            let h = home_with(&[".claude", ".codex", ".config/opencode"]);
            let mut env = Env::for_home(h.path());
            env.has_opencode_v2 = true;
            let path = h.path().join(name);
            let destination = h.path().join("destination");
            std::fs::write(&destination, body).unwrap();
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::os::unix::fs::symlink(&destination, &path).unwrap();
            assert_skipped_install_then_remove(&env, &path, || {
                assert_eq!(std::fs::read_link(&path).unwrap(), destination);
                assert_eq!(read(&destination), body);
            });
        }
    }

    #[test]
    fn agent_install_and_remove_preserve_private_instruction_modes() {
        let h = home_with(&[".claude", ".codex"]);
        let files = [
            h.path().join(".claude/CLAUDE.md"),
            h.path().join(".codex/AGENTS.md"),
        ];
        for path in &files {
            std::fs::write(path, "# Private instructions\n").unwrap();
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)).unwrap();
        }
        for on in [true, false] {
            apply_in(h.path(), on).unwrap();
            for path in &files {
                assert_eq!(
                    std::fs::metadata(path).unwrap().permissions().mode() & 0o777,
                    0o600
                );
                assert_eq!(block_of(&read(path)), on.then_some(BLOCK));
            }
        }
        let settings = h.path().join(".claude/settings.json");
        assert_eq!(
            std::fs::metadata(settings).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }

    #[test]
    fn install_and_remove_refuse_to_mutate_non_utf8_text() {
        for name in [".codex/AGENTS.md", ".claude/settings.json"] {
            let h = home_with(&[]);
            let p = h.path().join(name);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            let bytes = b"do not replace \xff\n";
            std::fs::write(&p, bytes).unwrap();
            for on in [true, false] {
                let err = apply_in(h.path(), on).unwrap_err();
                assert!(err.to_string().contains(&p.display().to_string()), "{err:#}");
                assert_eq!(std::fs::read(&p).unwrap(), bytes);
            }
        }
    }

    #[test]
    fn an_unreadable_instruction_link_is_skipped_not_replaced() {
        let h = home_with(&[".codex"]);
        let env = Env::for_home(h.path());
        let p = h.path().join(".codex/AGENTS.md");
        let missing = h.path().join("not-created");
        std::os::unix::fs::symlink(&missing, &p).unwrap();
        assert_eq!(state(&p, Kind::Block), State::Symlink);
        let report = install_report_with(&env).unwrap();
        assert!(report.changed.is_empty());
        assert_eq!(report.skipped[0].link.as_ref().unwrap().to, missing);
        assert_eq!(std::fs::read_link(&p).unwrap(), missing);
        assert!(!missing.exists());
    }

    #[test]
    fn a_valid_instruction_link_is_skipped_and_the_rest_installed() {
        let h = home_with(&[".codex", ".pi/agent"]);
        let env = Env::for_home(h.path());
        let p = h.path().join(".codex/AGENTS.md");
        let destination = h.path().join(".agents/AGENTS.md");
        std::fs::create_dir_all(destination.parent().unwrap()).unwrap();
        std::fs::write(&destination, "user instructions\n").unwrap();
        std::os::unix::fs::symlink("../.agents/AGENTS.md", &p).unwrap();
        assert_eq!(state(&p, Kind::Block), State::Symlink);

        let report = install_report_with(&env).unwrap();
        assert_eq!(report.skipped.len(), 1);
        let skipped = &report.skipped[0];
        assert_eq!(
            (skipped.path.as_path(), skipped.state),
            (p.as_path(), State::Symlink)
        );
        let link = skipped.link.as_ref().unwrap();
        assert_eq!(link.to, destination.canonicalize().unwrap());
        assert!(link.fix.contains("clove agents status"), "{}", link.fix);
        assert_eq!(block_of(link.paste.as_deref().unwrap()), Some(BLOCK));
        assert!(report.changed.iter().any(|t| t.what == "Pi extension"));
        let status = status_with(&env);
        assert!(status.iter().all(|t| t.path == p || t.state == State::Installed));
        assert_eq!(summary(&status), State::Symlink);

        for on in [true, false] {
            apply_with(&env, on).unwrap();
            assert_eq!(std::fs::read_link(&p).unwrap(), Path::new("../.agents/AGENTS.md"));
            assert_eq!(read(&destination), "user instructions\n");
        }
    }

    #[test]
    fn a_link_to_a_file_with_the_block_counts_as_installed() {
        let h = home_with(&[".codex"]);
        let env = Env::for_home(h.path());
        let p = h.path().join(".codex/AGENTS.md");
        let destination = h.path().join("shared.md");
        let body = format!("mine\n\n{}", link(&p, Kind::Block).paste.unwrap());
        std::fs::write(&destination, &body).unwrap();
        std::os::unix::fs::symlink(&destination, &p).unwrap();
        assert_eq!(state(&p, Kind::Block), State::Installed);
        let report = install_report_with(&env).unwrap();
        assert!(report.changed.is_empty() && report.skipped.is_empty());
        assert_eq!(summary(&status_with(&env)), State::Installed);
        apply_with(&env, false).unwrap();
        assert_eq!(read(&destination), body, "remove doesn't write through either");
    }

    #[test]
    fn symlinked_settings_are_skipped() {
        let h = home_with(&[".claude"]);
        let env = Env::for_home(h.path());
        let p = h.path().join(".claude/settings.json");
        let destination = h.path().join("settings.json");
        std::fs::write(&destination, "{}").unwrap();
        std::os::unix::fs::symlink(&destination, &p).unwrap();
        let report = install_report_with(&env).unwrap();
        assert_eq!(report.skipped.len(), 1);
        assert!(
            report.skipped[0]
                .link
                .as_ref()
                .unwrap()
                .fix
                .contains("clove hook claude")
        );
        assert!(
            report
                .changed
                .iter()
                .any(|t| t.what == "Claude Code instructions")
        );
        assert_eq!(read(&destination), "{}");
        assert!(!h.path().join(".claude/settings.json.before-clove").exists());
    }

    #[test]
    fn install_and_remove_keep_hard_links() {
        let h = home_with(&[".codex"]);
        let p = h.path().join(".codex/AGENTS.md");
        let shared = h.path().join("shared.md");
        std::fs::write(&shared, "user instructions\n").unwrap();
        std::fs::hard_link(&shared, &p).unwrap();
        for on in [true, false] {
            apply_in(h.path(), on).unwrap();
            assert_eq!(block_of(&read(&shared)), on.then_some(BLOCK));
            assert_eq!(
                std::fs::metadata(&p).unwrap().ino(),
                std::fs::metadata(&shared).unwrap().ino()
            );
        }
        assert_eq!(read(&shared), "user instructions\n");
    }

    #[test]
    fn install_then_remove_leaves_the_users_files_as_they_were() {
        let h = home_with(&[".claude", ".codex"]);
        let claude_md = "# mine\n\nkeep this\n";
        let settings = r#"{
  "model": "opus",
  "hooks": {
    "Stop": [{ "hooks": [{ "type": "command", "command": "say done" }] }]
  }
}
"#;
        std::fs::write(h.path().join(".claude/CLAUDE.md"), claude_md).unwrap();
        std::fs::write(h.path().join(".claude/settings.json"), settings).unwrap();

        let changed = apply_in(h.path(), true).unwrap();
        assert_eq!(changed.len(), 5);
        assert_eq!(summary(&status_in(h.path())), State::Installed);
        let md = read(&h.path().join(".claude/CLAUDE.md"));
        assert!(md.starts_with(claude_md.trim_end()), "{md}");
        assert!(md.contains("clove new <branch> --json"));
        let v: serde_json::Value =
            serde_json::from_str(&read(&h.path().join(".claude/settings.json"))).unwrap();
        assert_eq!(v["model"], "opus");
        assert_eq!(v["hooks"]["Stop"][0]["hooks"][0]["command"], "say done");
        assert!(has_hook(&v, "WorktreeCreate", HOOK_CREATE));
        assert!(has_hook(&v, "UserPromptSubmit", HOOK_ATTENTION));
        assert!(has_hook(&v, "PostToolUse", HOOK_ATTENTION));
        // A second install changes nothing.
        assert!(apply_in(h.path(), true).unwrap().is_empty());

        apply_in(h.path(), false).unwrap();
        assert_eq!(summary(&status_in(h.path())), State::Missing);
        assert_eq!(read(&h.path().join(".claude/CLAUDE.md")), claude_md);
        let v: serde_json::Value =
            serde_json::from_str(&read(&h.path().join(".claude/settings.json"))).unwrap();
        let before: serde_json::Value = serde_json::from_str(settings).unwrap();
        assert_eq!(v, before);
        assert!(!h.path().join(".claude/skills/clove").exists());
        assert!(
            !h.path().join(".codex/AGENTS.md").exists(),
            "created by install, gone on remove"
        );
    }

    #[test]
    fn an_old_block_counts_as_outdated_and_install_replaces_it() {
        let h = home_with(&[".codex"]);
        let p = h.path().join(".codex/AGENTS.md");
        std::fs::write(&p, format!("top\n\n{BEGIN}\nold words\n{END}\n\nbottom\n")).unwrap();
        assert_eq!(status_in(h.path())[0].state, State::Outdated);
        apply_in(h.path(), true).unwrap();
        let s = read(&p);
        assert!(s.starts_with("top\n\n") && s.ends_with("\n\nbottom\n"), "{s}");
        assert_eq!(block_of(&s), Some(BLOCK));
    }

    /// Files under `root` with their contents; clove's own bodies by name.
    fn tree(root: &Path) -> String {
        let mut out = vec![];
        let mut stack = vec![root.to_path_buf()];
        while let Some(dir) = stack.pop() {
            for entry in std::fs::read_dir(&dir).unwrap() {
                let p = entry.unwrap().path();
                let rel = p.strip_prefix(root).unwrap().display().to_string();
                if p.is_dir() {
                    out.push(format!("{rel}/"));
                    stack.push(p);
                    continue;
                }
                let body = read(&p);
                let body = match body.as_str() {
                    b if b == SKILL => "<SKILL>\n".to_string(),
                    b if b == TUNE_SKILL => "<TUNE_SKILL>\n".to_string(),
                    b if b == OPENCODE_PLUGIN => "<OPENCODE_PLUGIN>\n".to_string(),
                    b if b == PI_EXTENSION => "<PI_EXTENSION>\n".to_string(),
                    b => b.to_string(),
                };
                out.push(format!("{rel}:\n{body}"));
            }
        }
        out.sort();
        out.join("\n")
    }

    fn listed(root: &Path, ts: &[Target]) -> String {
        ts.iter()
            .map(|t| {
                let p = t.path.strip_prefix(root).unwrap().display();
                format!("{} | {p} | {:?}\n", t.what, t.state)
            })
            .collect()
    }

    /// Every agent's installed files and statuses, pinned: a refactor of the
    /// integrations must leave this file unchanged. `CLOVE_BLESS=1` rewrites it.
    #[test]
    fn install_status_and_remove_are_pinned() {
        let snap = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/testdata/agents-install.txt");
        let mut out = String::new();
        type Scenario<'a> = (&'a str, &'a [&'a str], &'a [(&'a str, &'a str)]);
        let scenarios: &[Scenario] = &[
            (
                "fresh",
                &[".claude", ".codex", ".config/opencode", ".pi/agent"],
                &[],
            ),
            (
                "existing files",
                &[".claude", ".codex", ".config/opencode", ".pi/agent"],
                &[
                    (".claude/CLAUDE.md", "# mine\n"),
                    (
                        ".claude/settings.json",
                        "{\"model\":\"opus\",\"hooks\":{\"Stop\":[{\"hooks\":[{\"type\":\"command\",\"command\":\"say\"}]}]}}",
                    ),
                    (
                        ".codex/AGENTS.md",
                        "top\n\n<!-- clove:begin (written by `clove agents install`; `clove agents remove` takes it out) -->\nold\n<!-- clove:end -->\n\nbottom\n",
                    ),
                    (".config/opencode/AGENTS.md", "# opencode\n"),
                    (".pi/agent/CLAUDE.md", "# pi claude\n"),
                    (".pi/agent/AGENTS.override.md", "# override\n"),
                    (
                        ".pi/agent/AGENTS.md",
                        "x\n\n<!-- clove:begin (written by `clove agents install`; `clove agents remove` takes it out) -->\nold\n<!-- clove:end -->\n",
                    ),
                ],
            ),
            ("pi via ~/.pi only, no claude", &[".pi", ".config/opencode"], &[]),
        ];
        for (name, dirs, files) in scenarios {
            let h = home_with(dirs);
            let root = h.path();
            for (rel, body) in *files {
                std::fs::write(root.join(rel), body).unwrap();
            }
            let mut env = Env::for_home(root);
            env.has_opencode_v2 = true;
            out += &format!(
                "## {name}\n### status before\n{}",
                listed(root, &status_with(&env))
            );
            let report = install_report_with(&env).unwrap();
            out += &format!("### install\n{}", listed(root, &report.changed));
            out += &format!("### skipped\n{}", listed(root, &report.skipped));
            out += &format!("### status\n{}", listed(root, &status_with(&env)));
            out += &format!("### files\n{}\n", tree(root));
            out += &format!(
                "### remove\n{}",
                listed(root, &apply_with(&env, false).unwrap().changed)
            );
            out += &format!("### status\n{}", listed(root, &status_with(&env)));
            out += &format!("### files\n{}\n\n", tree(root));
        }
        if crate::util::env_flag("CLOVE_BLESS") {
            write(&snap, &out).unwrap();
        }
        assert_eq!(read(&snap), out, "CLOVE_BLESS=1 rewrites {}", snap.display());
    }

    #[test]
    fn hook_snippets_are_pinned() {
        let claude = r#"{
  "hooks": {
    "WorktreeCreate": [
      { "hooks": [{ "type": "command", "command": "clove hook worktree-create" }] }
    ],
    "WorktreeRemove": [
      { "hooks": [{ "type": "command", "command": "clove hook worktree-remove" }] }
    ],
    "UserPromptSubmit": [
      { "hooks": [{ "type": "command", "command": "clove hook attention" }] }
    ],
    "PostToolUse": [
      { "hooks": [{ "type": "command", "command": "clove hook attention" }] }
    ]
  }
}
"#;
        assert_eq!(snippet("claude").unwrap().0, claude);
        let v: serde_json::Value = serde_json::from_str(claude).unwrap();
        assert_eq!(hooks_state(&v, CLAUDE_HOOKS), State::Installed);
        assert_eq!(snippet("opencode").unwrap().0, OPENCODE_PLUGIN);
        assert_eq!(snippet("pi").unwrap().0, PI_EXTENSION);
        assert!(snippet("codex").is_none() && snippet("agy").is_none());
    }

    #[test]
    fn agent_ids_are_unique() {
        let mut ids: Vec<&str> = AGENTS.iter().map(|a| a.id).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), AGENTS.len());
    }

    #[test]
    fn worktree_hooks_alone_are_outdated_and_install_adds_attention() {
        let h = home_with(&[".claude"]);
        let p = h.path().join(".claude/settings.json");
        let old = serde_json::json!({"hooks": {
            "WorktreeCreate": [{ "hooks": [{ "type": "command", "command": HOOK_CREATE }] }],
            "WorktreeRemove": [{ "hooks": [{ "type": "command", "command": HOOK_REMOVE }] }]
        }});
        std::fs::write(&p, old.to_string()).unwrap();
        assert_eq!(state(&p, Kind::Hooks(CLAUDE_HOOKS)), State::Outdated);
        apply_in(h.path(), true).unwrap();
        assert_eq!(state(&p, Kind::Hooks(CLAUDE_HOOKS)), State::Installed);
        let v: serde_json::Value = serde_json::from_str(&read(&p)).unwrap();
        assert_eq!(v["hooks"]["WorktreeCreate"].as_array().unwrap().len(), 1);
        assert_eq!(
            v["hooks"]["PostToolUse"][0]["hooks"][0]["command"],
            HOOK_ATTENTION
        );
    }

    #[test]
    fn broken_settings_json_is_left_alone() {
        let h = home_with(&[".claude"]);
        let p = h.path().join(".claude/settings.json");
        std::fs::write(&p, "{ not json").unwrap();
        assert!(apply_in(h.path(), true).is_err());
        assert_eq!(read(&p), "{ not json");
    }
}
