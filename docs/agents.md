# Coding agents

[← README](../README.md)

`clove agents install` teaches Claude Code, Codex, OpenCode and Pi to use clove. The instructions go in a short block between markers, leaving the rest of each file alone. Agents read `clove guide`, which matches the installed version.

## Claude Code

Installs a skill at `~/.claude/skills/clove/SKILL.md` and the `clove-tune` skill next to it, adds the instructions to `~/.claude/CLAUDE.md`, and adds native `WorktreeCreate` and `WorktreeRemove` hooks to `~/.claude/settings.json`. In repos clove manages, `claude --worktree` and subagent worktrees become clones. Elsewhere, the hooks make the same plain worktree Claude would.

It also adds `UserPromptSubmit` and `PostToolUse` hooks (`clove hook attention`). When the clone a session works in, or a clone the session made with `clove new`, has a PR that needs attention (failing checks, changes requested, unresolved threads, conflicts), Claude gets one line of context about it, once per change. When that PR is merged or closed, Claude hears it once, even after clove removed the clone, so it stops asking you to merge. A running session gets it on its next tool call or prompt; an idle one when you next write to it. The hook reads clove's cache only and prints nothing otherwise. → [PRs that need attention](commands.md#prs-that-need-attention)

## Codex

Adds the instructions to `~/.codex/AGENTS.md`. They tell Codex to run `clove prs --json` when it works on a clone's PR.

## OpenCode

Installs `skills/clove/SKILL.md`, `skills/clove-tune/SKILL.md` and `plugins/clove.js` in OpenCode's config directory: `~/.config/opencode` by default, `$XDG_CONFIG_HOME/opencode` with an XDG config home, or `$OPENCODE_CONFIG_DIR` when set.

Adds the instructions to `AGENTS.md` there. If that file is absent and `~/.claude` is a directory (or `~/.claude/CLAUDE.md` exists), clove leaves `AGENTS.md` absent so OpenCode reads `~/.claude/CLAUDE.md`, which clove creates or updates.

Registers a native `clove` worktree strategy to create, remove and list worktrees in repos clove manages. Other repos keep OpenCode's default Git strategy. Both strategies keep the branch when removing a worktree. The plugin also adds a hint to session context in managed repos.

In managed repos the plugin also gives the agent three tools. `clove_new` takes a branch (or `pr:123`) and an optional base, and returns the clone's path, name and branch. `clove_list` lists the clones. `clove_remove` removes one by name. It refuses a clone with uncommitted changes and passes clove's message back to the agent; with `force` set, it removes the clone anyway and the changes go to the trash with it.

The instructions tell OpenCode to run `clove prs --json` when it works on a clone's PR; the plugin doesn't add PR attention on its own.

The plugin checks whether a repo is managed when loaded. Reload or restart OpenCode after `clove init` or `clove deinit`.

Before uninstalling the plugin or downgrading OpenCode, remove any OpenCode worktrees that use the `clove` strategy, either through OpenCode or with `clove rm`. OpenCode tracks which strategy owns each worktree. `clove agents remove` can remove the clove plugin even if `opencode` is no longer on `PATH`.

## Pi

Installs `skills/clove/SKILL.md`, `skills/clove-tune/SKILL.md` and `extensions/clove.js` in `~/.pi/agent`, or `$PI_CODING_AGENT_DIR` if set. It adds the instructions to the first existing global context file in Pi's order: `AGENTS.override.md`, `AGENTS.md`, `AGENTS.MD`, `CLAUDE.md`, `CLAUDE.MD`. If none exists, it creates `AGENTS.md`.

Pi's `ExtensionAPI` has no native `WorktreeCreate` or `WorktreeRemove` hooks. The extension uses `before_agent_start` to add a repo-aware prompt guideline in repos clove manages, and registers the same `clove_new`, `clove_list` and `clove_remove` tools as the OpenCode plugin when a session starts in one. It leaves other repos alone. A second `before_agent_start` handler runs `clove hook attention --agent pi --session <id>` and, when the PR of the clone Pi is in or of one its session made needs attention, or was merged or closed, and Pi wasn't told yet, adds it as a message, so Pi hears it when you next prompt. `clove_new` passes the session id too, so clove knows which session made the clone.

## T3 Code

[T3 Code](https://github.com/pingdotgg/t3code) 0.1.16 and later can hand each thread's worktree to a command of the project's (`worktreeLayout` in `t3.json`). Point it at clove and every thread gets a clone with dependencies installed:

```json
{
  "worktreeLayout": {
    "create": "clove new \"$T3_WORKTREE_BRANCH\" --base \"$T3_WORKTREE_BASE\" --path \"$T3_WORKTREE_PROJECT_PATH\" --json",
    "remove": "clove rm --force $([ -z \"$T3_WORKTREE_BRANCH\" ] && echo --keep-branch) \"$T3_WORKTREE_PROJECT_PATH\""
  }
}
```

- `create` runs in the project folder, so clove finds the repo from there. T3 Code makes an empty folder per thread and checks that what the command leaves is a git worktree of the project on the thread's branch; a clone made with [`--path`](commands.md#a-clone-at-a-path-you-choose) is one. It runs the command again to restore a thread whose folder went (rewinding it with "Edit from here", for one), which mounts the clone there again. `T3_WORKTREE_BASE` is empty when the thread has no base; clove then uses its configured base.
- `remove` runs when you delete a thread and confirm "Delete the worktree too?", before T3 Code deletes the folder. T3 Code doesn't warn about uncommitted work there, and its agent may still have the folder open, so `--force`: the clone is unmounted anyway and goes to clove's trash with its changes, and `clove restore` brings it back for a day. T3 Code leaves `T3_WORKTREE_BRANCH` empty when the branch should stay, hence `--keep-branch`. A branch with commits that are neither pushed nor in the base stays either way.
- Without a `remove` command, T3 Code can't remove the clone (`git worktree remove` refuses it), says so, and leaves the folder. `clove rm <folder>` removes it.
- T3 Code approves the exact command strings once, in its project settings. Repos that are only part of a multi-repo project aren't covered: the recipe makes the project folder's clone.

## Tuning a repo

The `clove-tune` skill turns [setup suggestions](suggestions.md) into tested steps. Ask an agent to "tune clove for this repo": it runs `clove suggest --json`, merges and fixes the suggestions by reading the repo, tests each one in a clone it makes and removes (the failure without the step, the pass with it), and shows you the config diff before writing. It never touches other clones. Codex has no skills; `clove guide` gives it the same steps.

## After an upgrade

What `clove agents install` writes belongs to the clove version that wrote it, so new hooks and instructions would otherwise wait for you to run it again. Instead, the first run of a newer clove refreshes it: any CLI command, the TUI, the app, or the service's next tick. The CLI says so on stderr, once:

```
clove: updated the agent setup for clove 0.1.34 (Claude Code skill, Claude Code hooks); restart running agent sessions to pick it up
```

The TUI and the app show it as a notice. When the service did it, the next CLI command, TUI or app start tells you. `--json` runs, hooks and the service stay quiet and leave the notice for later.

Only pieces clove wrote and nobody changed since are rewritten. `~/.clove/agents.json` keeps the version that last wrote the setup and a hash of clove's part of each file. A skill new in this version (like `clove-tune`) is added where clove's own skill is installed. Any other piece that is missing (never installed, or taken out by `clove agents remove` or by hand) stays missing, and one you edited (a hook taken out of `settings.json`, say) stays as you left it; `clove doctor` and `clove agents status` still call it outdated, and `clove agents install` puts it back. An older clove (the app and the CLI at different versions) never rewrites what a newer one wrote.

When clove's version hasn't changed, the check reads that one small file and nothing else.

To turn it off, set `auto_update = false` under `[agents]` in `~/.config/clove/config.toml` (`clove config set agents.auto_update false --layer all` in any managed repo, or the app's Settings with "all repos"), or set `CLOVE_NO_AGENT_UPDATE=1`. `CLOVE_NO_AGENT_HOOKS=1` turns it off too, along with every other write to agents' files.

## Their sessions

clove also reads the agents' own logs, locally, to link each session to the clone it made or worked in: `clove sessions`, `J` in the TUI, and the app's sessions page, where a session reads as a conversation and a live one follows as the agent writes. → [Agent sessions](commands.md#agent-sessions)

## Commands

- `clove hook claude` prints the settings block.
- `clove hook opencode` prints the OpenCode plugin.
- `clove hook pi` prints the self-contained extension.
- `clove hook attention` is the PR attention hook (Claude Code JSON on stdin; `--agent pi --dir <path> --session <id>` for plain text).
- `clove agents status` shows what's installed.
- `clove agents remove` takes the integration out.
- `clove doctor` flags missing or outdated integrations, including pieces an upgrade left alone because you changed them.
