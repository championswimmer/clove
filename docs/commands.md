# Commands and interfaces

[← README](../README.md)

Every command and flag with its help text: [commands reference](reference/commands.md).

## Commands

```
# create
clove new feat/login             # branch from origin/main, or check out an existing branch
clove new feat/login -x claude   # ...and start an agent in it
clove new pr:123                 # pull request #123 as branch pr/123; `git pull` there gets its new commits
clove new https://github.com/o/r/pull/123  # the same, pasted from the browser
clove adopt ../old-worktree      # turn a plain git worktree into a clone on its branch
clove new feat/x --path ~/w/x    # make it at a folder you (or a tool) chose; macOS

# work
clove ls                         # clones, branch, dirty/ahead/behind, own disk (… until measured); forks as a tree (--flat: one list)
clove cd feat-login              # jump to a clone; `clove cd` alone goes back to the main checkout
clove run feat-login -- pnpm test   # run inside the clone's dev environment
eval "$(clove env)"              # in a clone: CLOVE_CLONE, CLOVE_PORT_OFFSET, ... (--json; see configuration.md)
clove diff                       # in a clone: its changes against the base, committed or not
clove diff feat-login --packages # changed lines per package (--stat: per file)
clove rename swift-basil login   # rename a clone; its branch follows if named after it and unpushed
clove rename login --branch fix/login  # rename only its branch; the folder stays
clove group feat-a feat-b billing  # file clones under a group (see Groups below; --clear takes them out)
clove groups                     # groups with their clones, and the ones branch names suggest
clove update                     # in a clone: rebase onto the latest base, rerun changed setup steps
clove setup                      # in a clone, after a pull: rerun the setup steps that changed
clove ps                         # what uses this clone: pid, program, the app it runs in, ports, age (--all: every clone)
clove ps feat-login --stop       # stop them, asking first (--pid N: just one, --kill: SIGKILL what ignores it after 3s)
clove sessions                   # agent sessions linked to this clone: made it, ran in it, on its branch (--all: every clone)
clove sessions show 7d1c2a40     # print one's conversation (--last N items, --full results)
clove sessions resume 7d1c2a40   # rejoin it: its agent's resume command, in the folder it ran in (--dry-run prints it)
clove prs                        # PRs of this repo's clones: failing checks, review, conflicts, merged, linked session (--all: every repo)

# clean up
clove rm feat-login              # unmount, move it to the trash, and delete the branch unless it has unpushed work (--keep-branch keeps it)
                                 # --purge deletes for good instead of moving it to the trash
                                 # refuses uncommitted changes; --force removes it anyway, and they go to the trash with it (gone for good with --purge)
                                 # with forks: --with-forks removes them too (deepest first), --keep-forks leaves them; a terminal asks
                                 # runs the steps' teardown first: --strict-teardown keeps the clone if one fails, --no-teardown skips them
clove close feat-login           # give up on it: close its PR, trash the clone, delete its branch here and on origin (asks; -y skips)
                                 # --keep-remote keeps origin's branch, --comment "superseded by #12" posts on the PR
clove prune                      # remove clones whose PR is merged, and their branches
clove prune --branches           # local branches outside clones whose change the base already has
clove schedule                   # what clove does on its own and when: rules, settings, last and next run
clove restore feat-login         # bring it back from the trash, files and checkpoints as they were (--as <name> when the name is taken)
clove trash                      # removed clones that can come back: age, disk held (checkpoints included), how they went
clove trash empty                # delete them for good (--older-than 2d, or name entries)
clove log                        # what clove removed, when, why, and how to get it (or the branch) back
clove stats                      # timings for clones, golden image builds, removals and more
clove du                         # disk per clone, shared blocks once, and what removing each frees (see docs/disk-usage.md)

# checkpoints and forks (see docs/design/checkpoints.md)
clove checkpoint feat-login      # freeze it as it is now, uncommitted and ignored files included (~0.05s)
clove checkpoints feat-login     # its checkpoints, and the disk each one holds
                                 # they go to the trash with the clone and come back with `clove restore`; --purge deletes them
clove rewind feat-login          # back to the newest one (~1.5s); `clove rewind feat-login before-rewind` undoes it
clove fork feat-login a b c      # three new clones of its current state, on their own branches

# maintain
clove refresh                    # bring the golden image to the latest base (incremental)
clove refresh --cancel           # stop the refresh running now (the service's too); the image stays
clove refresh --follow           # watch the refresh running now, step by step, until it ends
clove deinit --all               # stop using clove on this repo (see below)
clove doctor                     # check the setup, with a fix for each problem
clove repos                      # every repo clove manages, golden state, merged clones
clove repos --candidates         # git repos in your code folders clove could manage
clove repos move web 1           # put web first; the TUI and the app list repos in the same order
clove repos group mono infra Work  # file repos under a group: a section of the repo list
clove upgrade                    # Homebrew upgrade of clove and the app, then restart the service (--check: just look)
clove feedback "love the map"    # a private note to the maintainer (--email for a reply, --no-details: the message alone)

# configure
clove config get                 # each setting, its value, and the file it comes from
clove config set fetch false     # change one setting (--layer team|all; default: you, this repo)
clove config --edit              # open your settings for this repo (--edit team, --edit all)
```

## Interfaces

Every feature is in three places:

- **The CLI** above. Every command takes `--json`; `clove new --json` prints the clone's path, branch and timings.
- **The terminal UI:** `clove` on its own (or `clove tui`), with mouse support.
  - Press Space to skip the opening animation. Set `CLOVE_SPLASH_MS=0` to skip it every time or choose a duration in milliseconds (default 1,150).
  - A sidebar lists every repo, its clones, and whether its golden image is fresh. `(` and `)` move the current repo up or down the list.
  - `s` settings (Enter edits or toggles, ←/→ picks the file it saves to, `x` resets) · `g` clean up · `L` removal history · `t` repository timings · `A` add a repo (in its preview, `l` changes where clones live before the first build) · Enter quits into the selected clone.
  - `p` lists the processes using the selected clone (also shown in its details, and as ◉ on its row), and stops one (`x`) or all (`X`) after asking.
  - `J` lists the agent sessions linked to the selected clone (the best title is in its details); Enter joins one: the agent takes the terminal and the TUI comes back when it exits.
  - `O` opens the repo itself (its own checkout, not a clone) in `$EDITOR`.
  - `v` shows a clone's changes: a file list (`g` groups it by package) beside a split or unified diff (`s`), syntax-highlighted, with changed words marked. Lockfiles, generated and large files start folded (`z` opens one); `e` opens a file in `$EDITOR`.
- **The desktop app** (macOS and Linux): repositories open in List. Select **Golden image** for the commit, generation and build steps. Switch to **Map** to explore the forks or **Disk** to see how much space each clone uses. **[Timings](#timings)** compares recent runs and medians for this repository. You can also open it from the timing chart when you select the golden image on the map. Every repository opens in the view you picked last: List, Map, Disk or Timings. The app opens again on the page you left, for each machine; a clone's diff or agent sessions reopen on its repository instead, in case the clone is gone. On the map, the question mark beside the legend (or **Legend** in narrower windows) lets you show full clone status, **Worktrees** reveals other Git worktrees and **Details** expands the selection. **Trash** sits below **Cleanup** in the sidebar. Open **Tools** for History, Doctor and Disk usage. Search for **Clone timings** in the command palette to choose this repository or all repositories. Open **History** for removals and timings across repositories, or **Settings** for general and repository preferences. To work in the repo's own checkout rather than a clone, right-click it in the sidebar for **Open repo in** your editor or terminal, or **Reveal repo in** Finder (Files on Linux). The editor and terminal buttons on the golden image card, the title bar's when no clone is open, and the command palette open it too.
  - Right-click a repository or focus it and press Shift-F10 to choose a color. Pick a preset, use **Custom color** for the picker or a hex value, or select **Automatic** to reset it. Colors are saved locally for each machine and repository.
  - Click a repository's mark (its letter or icon) to pick its icon and color without opening it. **Icon** in the right-click menu offers images the repo already tracks: favicons, `logo.*`, `icon.*` and `appicon.*` files, `apple-touch-icon`, brand marks, app icons (Icon Composer `.icon` bundles, Xcode `AppIcon.appiconset`, Android `mipmap-*/ic_launcher`, Tauri's `icons/`) and the JetBrains `.idea/icon.svg`. Brand folders such as `public/`, `assets/`, `build/` and `.github/` rank first. Images under `node_modules`, `vendor`, test folders or folders of other companies' logos (`partners/`, `pricing/`, `integrations/`…) are skipped, as are files over 512 KB. One icon at several sizes shows once, at its biggest. Each icon is trimmed to what it draws and squared: one that fills its square, like an app icon, shows edge to edge; a logo on transparency sits on the mark's tinted tile, so every mark has the same footprint. Nothing is picked by default; **Letter** goes back to the first letter on its color. Like colors, the pick is saved for each machine and repository.
  - Open **Doctor** under **Tools** to review issues. Supported fixes have buttons. **Details** shows commands and additional guidance. **Review cleanup** previews changes before you apply them.
  - Click the right edge of the sidebar to collapse or expand it. Drag a repo in the sidebar to reorder it, or focus it and press Alt-↑ / Alt-↓ (⌥ on macOS).
  - `D` on a clone opens the same diff view, built on [@pierre/diffs](https://diffs.com). Changed images show before and after, with their size in pixels and bytes. A clone's details on the map list the processes using it, with stop buttons; the list and map mark clones in use, and the palette has "Processes using …". The same details list its agent sessions. A row shows what the clone is for (its best session title) and a count that opens them. They open on a sessions page (also from the map's ring, the clone's menu and the palette): the clone's sessions on the left, subagents under their parent, and the conversation on the right, with prompts, answers, edits as diffs, commands with their output and todo lists, tool steps folded between messages, find in place, a minimap of the prompts, and "Resume" in your terminal. A live session follows as the agent writes.
  - The first launch opens a welcome window before the app: **Watch intro** plays the website's intro, and **Open Clove**, the intro's end or Escape go on to the app. Watch it again from **Watch intro** in the title bar or **Watch the intro** in the command palette: the app steps aside and the window opens on a "Meet clove" card, then starts by itself. Close the title bar's button with its ×; the palette keeps it.
  - Open the quick popover from the menu bar on macOS or the tray icon’s menu on Linux. Expand a repository to see its clones. When a new version is available, choose **Update** in the title bar to see what’s new and update in place.

## Timings

Open **Timings** in a repository, press `t` in the terminal UI or run `clove stats`. The desktop chart shows up to 12 recent runs of the selected operation, oldest on the left. Hover over a bar for its duration or open **Recent runs** for the list. The median and 90th percentile use all retained runs. The 90th percentile is the time that 90% of runs finished within.

- **Clone creation** counts each recorded clone, including forks. Forks made together share the batch duration. Clove counts a setup rerun when the clone spends more than one second in setup. Under **Median time per step**, “6 of 347 clones” means only six clones ran that step. Its median uses those six runs.
- **Golden image builds** cover initialization and refreshes. The build duration is the sum of the recorded step times.
- **Remove clone** includes manual and automatic removals. Each run records whether the clone moved to Trash or was deleted permanently. A deferred request counts when removal completes. Time waiting for the clone to become free is excluded. **Purge from Trash** measures each entry deleted from Trash separately.
- Other operations include restores, updates, checkpoints, rewinds, mounting, unmounting, worktree removals and fork batches. The fork row counts one run per batch.

Clove keeps the new operation records locally in each repository’s state directory. Each record has an operation, completion time, duration and, for removals, the method. At 2,000 entries, `operations.jsonl` keeps the newest 1,000. Only completed operations recorded by an updated version appear. Earlier removal history has no durations.

Use `clove stats --all-repos --json` to get the per-repository totals and recent samples. The `operations` array contains a run count, median, 90th percentile and up to 12 recent samples per operation. Durations are in milliseconds. The `--limit` option controls the number of recent clone creations.

## Processes using a clone

A clone can't be removed, rewound or unmounted cleanly while something has files open in it. `clove ps` says what: each process, the app it runs under (found by walking its parents to a terminal or editor, with an agent like `claude` or a `tmux` in between), its listening ports and age. A daemon with no app over it says `no app`. Helpers clove stops by itself before an unmount, removal or rename (git's fsmonitor daemon, which `core.fsmonitor` leaves in every worktree you run git in, and daemons started from the clone whose parent exited) are marked `(helper)` and don't count as in use. A removal asked while the clone is in use waits for these; stopping them lets it go right away.

Stopping sends SIGHUP to shells (an interactive shell ignores SIGTERM; closing its window sends the same) and SIGTERM to the rest. clove re-checks that each process still uses the clone first, and never stops itself, its UIs, the shell running the command, or another user's process.

Cost: one `lsof` for all of a repo's clones (about 130ms on macOS whatever the clone count; a walk of /proc on Linux), plus syscalls for each process. The TUI scans every 10s while its main view shows and every 3s with the list open; the app every 20s for its markers and every 4s while a list shows. Both pause while their window is in the background, and rescan after a stop or a manual refresh. The background service never scans.

## Agent sessions

Coding agents keep logs of their sessions. `clove sessions` reads them to say which sessions worked on a clone, and how sure the link is:

- **made:** it ran `clove new` (or `fork`) for the clone: the path the command printed, or the name it gave within 15 minutes of the clone's birth.
- **worked:** it ran inside the clone's folder.
- **branch:** it ran in the main checkout on the clone's branch.
- **touched:** 3+ of its tool calls name the clone's folder. Coordinating sessions touch many clones, so these never name a clone.

A renamed clone keeps its sessions: clove records its past names and folders. A subagent's one-line description is usually the best answer to "what is this clone for".

| Agent | Logs | Conversation | Resume |
|---|---|---|---|
| Claude Code (and subagents) | `~/.claude/projects` | yes | `claude --resume <id>` in its project folder |
| Codex | `~/.codex/sessions` | yes | `codex resume <id>` |
| pi | `~/.pi/agent/sessions` | yes | `pi --session <log>` |
| Antigravity (`agy`) | `~/.gemini/antigravity-cli` | yes (its transcript copy) | `agy --conversation <id>` |

agy's summaries database gives each conversation's workspace folders, and its transcript copy the tool calls: the clones they name and the ones `clove new` made. When the database or a transcript of the window changes, clove reads that window's transcripts again.

Each agent is one entry in `AGENTS` (`crates/clove-core/src/agents.rs`), with its session reader in `crates/clove-core/src/sessions`; the index, the links, the CLI and both UIs read that table. Resuming refuses while the session still runs (Claude says which sessions run in `~/.claude/sessions`; for the others clove looks for the id in their processes' command lines) and mounts the clone first when needed.

Everything stays on the machine and clove only reads the agents' folders. Its index (`~/.clove/sessions/index.json`) records, per log file, its size and how far it was read, so a refresh reads only appended bytes: the first scan of 30 days (`CLOVE_SESSIONS_DAYS`) of logs took 1.3s for 5.6 GB here, a warm one 20ms. A conversation is read a page at a time from an index of line offsets. Nothing scans in the background: only `clove sessions`, the TUI (every minute while in front) and the app (the same) do. An open conversation watches its log file and reads only what was appended, so a live session follows without polling.

## PRs that need attention

`clove prs` lists the PRs of a repo's clones (open, merged or closed; `state` in `--json`) and flags the open ones that need someone: checks failing (by job name), a review asking for changes, unresolved review threads, merge conflicts. Each row names the agent session most tied to the clone (the strongest link, made over worked in over the rest, then the latest), with ● when it runs now. A ● before the reason means you haven't seen it in `clove prs` yet; `--json` reports `new` but never marks it seen.

```
CLONE       PR     NEEDS                                              AGENT
feat-login  #42    ● CI failing in rust-linux; review requests changes  ✻ claude 7d1c2a40 ●
fix-race    #43    -                                                  -
feat-cache  #40    merged                                             ✻ claude 2be0917c
```

The TUI shows `#42!` in red at the front of the clone's CHANGES cell (hover for the reasons) and a `pr` line in its details. The app shows the same rose `#42!` in the clone list and on the map's label, a rose PR badge at the clone's shoulder on the map (hover for the reasons), and the reasons next to the PR in its details.

Coding agents hear about it too, once per change:

- **Claude Code:** `clove agents install` adds `UserPromptSubmit` and `PostToolUse` hooks running `clove hook attention`. When the session's folder is in a clone whose PR needs attention, or the session made the clone, and that is new since this agent was last told for the clone, it prints the hook JSON `{"hookSpecificOutput": {"hookEventName": "PostToolUse", "additionalContext": "clove: PR #42 for this clone needs attention: CI failing in rust-linux; review requests changes. ..."}}` ([Claude Code hooks](https://code.claude.com/docs/en/hooks), "Add context for Claude"). Otherwise it prints nothing.
- **Pi:** the extension does the same from `before_agent_start`, as a message in the session, passing its session id with `--session`.
- **Codex and OpenCode:** their instructions tell them to run `clove prs --json` when working on a PR.

A running session gets it on its next tool call or prompt. An idle open session gets it when you next write to it. Nothing wakes or resumes a session.

**Merged and closed.** Once per session, an agent also hears that the PR was merged or closed, so it stops asking you to merge it:

| When | It says |
|---|---|
| merged, `prune.auto` on | `` clove: PR #42 for this clone was merged. Nothing left to do on it; clove removes the clone on its own once git has been quiet in it for an hour (`clove log` lists removed clones). `` |
| merged, `prune.auto` off | `` ... was merged. Nothing left to do on it; `clove rm feat-x` removes the clone. `` |
| merged, work after it | `` ... was merged, but clove keeps the clone (2 commits after it); `clove rm feat-x` removes it once that is no longer needed. `` |
| closed | `` ... was closed without merging. `clove rm feat-x` removes the clone if the work is dropped. `` |
| removed since | `` clove: PR #42 for clone feat-x was merged, and the clone is gone (auto-pruned; `clove log` lists it). Nothing left to do on it. `` |

"Auto-prune on" means the service's PR watcher ran in the last three minutes with `prune.auto` set. After clove removes a clone, its entry in `clove log` keeps the PR and the sessions that made it, so a session still hears it on its next call, for three days.

**Which sessions.** The hook matches the session's folder to a clone, and also the session itself to the clones it made. `clove new` and `clove fork` record the session from the environment each agent gives its commands (`CLAUDE_CODE_SESSION_ID` for Claude Code, subagents included, `PI_SESSION_ID` for Pi; the Pi extension's `clove_new` tool passes it itself), and Claude Code's `WorktreeCreate` hook records the hook's `session_id`. The hook then compares that with the `session_id` in its input, or `--session`. So an agent that makes clones with `clove new`, works on them by path and waits for review still hears about each one. Clones made before this, or from the TUI or the app, match by folder only.

"New" is kept per viewer and clone in `attention-seen.json` in the repo's state folder: what you saw in `clove prs`, and what each agent was told (merged and closed notices per session, for 30 days). A reason that appears is new; a failing check is new again after a push that fails again; a reason that goes away and comes back is new.

Cost: nothing extra per call. The fields ride on the PR watcher's one GraphQL request per repo (checks of the PR's last commit, review decision, review threads, mergeability; merged and closed come from the PR's state, which it always asked for). GitHub prices that request at 5 points for 30 clones instead of 1, once a minute while the service watches PRs (of 5,000 an hour). The hook and the UIs only read the cache; the hook ignores a check older than an hour for attention, not for merged or closed. Per call the hook reads each clone's `meta.json`, and only with a session id or outside any clone, the removal log's lines that name a PR.

## Checking out a pull request

`clove new pr:123` makes a clone of pull request #123 on a local branch `pr/123`. You can also paste the PR's GitHub URL (`https://github.com/owner/repo/pull/123`, with or without `/files` and the rest). clove fetches `refs/pull/123/head` with plain git, so PRs from forks work without adding the fork as a remote.

`pr:123` comes from the remote of the repo's `base` setting: origin by default, `upstream` with `base = "upstream/main"`. That covers the usual fork setup, where origin is your fork and the PRs live on the repo you forked. A URL comes from whichever remote points at its repository, so a link to the upstream repo works even when origin is your fork. When no remote does, clove says so instead of making the clone.

Where the branch pulls from and pushes to depends on the PR. clove asks GitHub through `gh`:

- **A branch of the same repository:** `pr/123` tracks that branch, so `git pull` and `git push` work as on any branch.
- **A fork's branch, with "Allow edits by maintainers" on, and you can push to the repo:** `pr/123` tracks the contributor's branch on their fork, by URL (ssh or https, like the PR's remote). `git pull` gets their new commits and a plain `git push` puts your fixups on their branch, so they show up in the PR. No remote is added.
- **Otherwise** (edits not allowed, no push access, the fork was deleted, `gh` missing, a remote that isn't on GitHub): `pr/123` tracks `refs/pull/123/head`. `git pull` still gets the contributor's new commits, but `git push` can't reach the PR. `clove new` says which case it is when it makes the clone.

Git has no per-branch setting for where a push goes, and the local name `pr/123` differs from the contributor's branch name. So for the first two cases clove sets `push.default = upstream` for `pr/123` only, with an `includeIf "onbranch:pr/123"` entry in the repo's git config that includes `.git/clove-push-upstream.gitconfig`. Other branches keep your `push.default`.

`clove prs`, the PR watcher and auto-prune ask GitHub about the base's remote too. With origin as your fork, a PR from your fork's branch to the upstream repo counts as the branch's PR.

- In the terminal UI, type `pr:123` or paste the URL in the new clone's branch field (`n`); the line below says which PR it will check out.
- In the desktop app, **Check out a pull request** in the new clone dialog starts the field with `pr:`. Type the number, or paste the URL, and pick **Pull request #123**.

## Updating a clone

`clove update [clone]` (or `--all`):

1. fetches the base
2. rebases the clone's branch onto it (`--merge` merges instead; `update.strategy = "merge"` makes that the default)
3. reruns only the setup steps whose inputs changed, so a new lockfile or proto change comes with it

- **Uncommitted changes are refused,** unless `--autostash`, which sets them aside and reapplies them after. `update.autostash = true` in your own config (all repos, or yours for this repo, not the team's `.clove.toml`) makes that the default; `--no-autostash` refuses them for one run.
- **At a terminal it offers to autostash once.** When it refuses a single clone for uncommitted changes, `clove update` asks `Set the changes aside and reapply them after this update?`; yes updates with `--autostash`, without changing the setting. The TUI asks the same in a dialog, and the app's toast has an "Autostash and update" button. Scripts, agents, `--json` and `--all` get the error and exit 1, as before.
- **On a conflict it stops** in git's usual state and lists the files. Fix them and `git add` them, then `clove update --continue`, or `clove update --abort` to put the branch back.
- **It offers to resolve conflicts with Claude.** At a terminal, `clove update` asks `Resolve with Claude? [y/N]`; `--resolve` skips the question, or starts it on a clone already stopped. Claude runs interactively in the clone, told to resolve only what's clear, regenerate lockfiles and generated code rather than merge them, build or test what it touched, then `clove update --continue`, and to stop and explain anything that needs your call. It never pushes or aborts. The TUI's `R` and the app's "Resolve with Claude" (in your chosen terminal) do the same. `update.resolver` picks the command (`claude --model opus`, `codex`) or turns it `off`.
- **With `--all`,** a conflict in one clone doesn't stop the others.
- **It never pushes.** After rebasing a branch that was already pushed, it reminds you to push with `--force-with-lease`.
- In the terminal UI, `U` updates the selected clone (or continues once the conflicts are fixed) and `X` aborts; the desktop app has the same in the clone's menu. All three show a clone stopped on conflicts.

## Renaming a clone

`clove rename <clone> <new-name>` (alias `mv`) gives a clone a better name than the generated one, or one that matches its work:

- **Everything named after the clone moves:** its folder (`<repo>.clove/<new-name>/<repo>`), its disk image or subvolume, its git registration (`.git/worktrees/clove-<new-name>`), its record and logs.
- **The branch follows** when it was named after the clone (`feat/login` for `feat-login`, or the generated name) and has no upstream. A pushed branch keeps its name, since renaming it would leave the remote branch and any PR behind; `--branch <name>` renames it anyway, `--keep-branch` never touches it.
- **It refuses while something works in the clone** (a shell, an editor, a dev server, an agent), naming them: they'd lose their working directory. Close them, or pass `--force`. A shell with clove's shell integration that runs the rename from inside the clone follows it to the new path.
- **If it fails partway, everything goes back.** A rename that was killed is put back by the next rename or `clove gc --apply` (`clove doctor` points at it).
- **To rename only the branch**, leave out the new name: `clove rename login --branch fix/login`. The clone keeps its name and folder, so it doesn't refuse while something works in it. A pushed branch is renamed too, but the remote branch and any PR from it keep the old name; clove says so (`pushed` in `--json`). Agent sessions on the old branch stay linked to the clone.
- In the terminal UI, `N` renames the selected clone, and "only the branch" in that dialog renames just its branch; in the desktop app, "Rename…" is in the clone's menu (on the list and on the map) and the command palette, and `r` renames the selected clone on the list. Its "Branch only" choice renames just the branch.

## A clone at a path you choose

`clove new <branch> --path <dir>` makes the clone at `<dir>` instead of `<repo>.clove/<name>/<repo>`. It's for tools that decide where each worktree goes, like [T3 Code](agents.md#t3-code). macOS only for now; on Linux it fails with a message saying so.

- **`<dir>` is the worktree.** clove mounts the clone's volume at `<dir>` and git registers `<dir>` itself, so `git worktree list`, `git rev-parse --show-toplevel` and the tool all see the same path. `<dir>` must be empty or missing; its parent can hold anything.
- **Running it again succeeds.** If the clone on that branch is already at `<dir>`, `clove new` mounts it if needed (after a reboot, or when the empty folder was deleted) and prints it. Another clone there, or the same clone on another branch, is an error.
- **An empty `--base` means the configured base,** so a tool can always pass `--base "$VAR"`.
- **Remove it by path:** `clove rm <dir>`. It unmounts the volume and deletes the empty folder; the clone goes to the trash, and `clove restore` brings it back at `<dir>`.
- **Deleting `<dir>` while the clone is mounted** stops at the mount point: the files inside go, the volume stays. `clove ls` and the app then show the clone as "worktree deleted", and `clove gc --apply` (or the service's cleanup) removes it.
- **It shows up like any clone** in `clove ls`, the terminal UI and the app, which mark it (`--path` in the TUI's details, "set by --path" in the app's). `rename` keeps it in its folder. A `fork` of it lives in the clone root.
- The volume's own files (`.fseventsd`, `.metadata_never_index`, `.clove-env`) sit in `<dir>`. clove adds them to the repo's `.git/info/exclude` so `git status` stays clean. The spare isn't used for these clones, so they take ~0.7s more to mount.

## Groups

A group is a name you file clones under, to keep related work together: `billing`, `onboarding`, a release. Groups are yours. clove keeps them with each clone's record under `~/.clove`, not in `.clove.toml`, so teammates don't see yours.

```
clove group feat-a feat-b billing   # file clones under billing (a new group, or an existing one)
clove group feat-a --clear          # take it out of its group
clove group feat-a billing --with-forks   # its forks (at any depth) move too
clove group feat-a                  # its group, or the one its branch suggests
clove group --rename billing money  # rename a group; its clones move with it (renaming onto an existing group merges them)
clove group --color billing plum    # bottle, sage, teal, blue, plum, red, amber or slate
clove group --ungroup billing       # dissolve it; the clones stay, ungrouped
clove groups                        # groups, their clones, and suggestions with the command to apply each
clove new feat/billing-x --group billing   # file a new clone right away (agents do this too)
clove ls --group billing            # only that group's clones; plain `clove ls` lists clones under a heading per group
```

- **One group per clone, at most.** Clones without one stay as they always were.
- **Groups follow the clone.** A fork joins its parent's group, and a rename or a `clove restore` keeps it.
- **Forks after that are their own.** Moving or ungrouping a clone leaves its forks where they are, unless `--with-forks` (the app and the terminal UI offer "also move its N forks", on by default). A fork filed in another group still shows next to its parent, with a dot in its own group's colour on the map and its group named in the list.
- **A group lives while it has clones.** Removing its last clone, or `--ungroup`, ends it. Neither removes a clone.
- **Suggestions, never automatic.** clove reads the first word after a branch's type prefix (`billing` in `feat/billing-retry` and `fix/billing-rounding`; prefixes like `feat`, `fix`, `chore`, `docs`, `refactor`, `ci`, `test`, `perf`, `build`, `release`, `hotfix` are skipped, and so is a leading `<you>/`). It suggests a group when two clones share that word, forks of one clone counting once, or when the word names an existing group. You apply it or not.
- **Colours** come from the same palette as machines, so the list, the map and the terminal agree. A new group takes the next colour no other group in the repo has; `--color` picks one. Colours sit in `groups.json` next to the clones' records.

In the terminal UI, `G` moves the selected clone (or the marked ones) to a group: pick one, the suggestion, "group these N", or type a new name. The list shows a heading per group. In the desktop app, "Move to group" is in a clone's menu, `g` opens the same choices for the selected or picked clones, and you can drag rows onto a group's heading. The list folds each group's section; its heading's menu renames, recolours or ungroups it. On the map, a group's clones sit together in a light band of its colour, its name written along the band's outer edge: the dot picks the colour, the name or a click on the band opens the same menu. The filter beside the view switch in List and Map shows only some groups (and the ungrouped) in both views; the app remembers it per repo. Shift-drag on empty map space picks several clones (Shift- or Cmd-click adds or drops one), and `g` or the bar that appears moves them all; the list's checkboxes share that pick.

## Repo groups

Repo groups sort a long repo list into sections: `Work`, `Personal`, a client. Every surface shows the same sections, because clove keeps them in `~/.clove/repo-groups.json`. With no groups, the list stays flat, as it always was.

```
clove repos group mono infra Work     # file repos (names, or paths in them) under Work, new or existing
clove repos group --clear infra       # take it out of its group
clove repos group --rename Work Railway   # rename; renaming onto an existing group merges them
clove repos group --move Railway 1    # put Railway first among the groups
clove repos group --ungroup Railway   # dissolve it; the repos stay, ungrouped
```

- **One group per repo, at most.** A group lives while it has a repo; removing its last one, or `--ungroup`, ends it.
- **Ungrouped repos come first**, without a heading, then each group in its order. Within a section, repos keep the order `clove repos move`, the app and the terminal UI give them. `clove repos` prints a heading per group, and `--json` gives each repo's `group`.
- In the desktop app, right-click a repo for **Move to group**, which lists the groups, **New group…** and **Remove from group**. Drag a repo into another group's section, or onto a folded group's heading. Alt-↑ / Alt-↓ moves the focused repo across a group's edge too. Drop a repo on the middle of another repo to group the two: into that repo's group, or into a new one you name. Click a heading to fold it; a folded group still shows the repo you're in. Drag a heading to move its whole group, or focus it and press Alt-↑ / Alt-↓. Right-click a heading to rename it, move it up or down, or ungroup it. Folded groups are remembered per machine. In the collapsed sidebar, each group is one tile with its mark; hover or click it to list its repos beside the rail. Drag a repo there to reorder the group, or out onto the rail: onto another group's tile to move it there, or between the ungrouped repos, which slide apart, to take it out of its group. A group's mark is a grid of its repos' marks; **Icon** in a heading's menu can use one repo's mark instead.
- The terminal UI's sidebar shows a heading where each group starts.

## Closing a PR

`clove close <clone>` is for work you're dropping. It asks GitHub (through `gh`) for the clone's PR and shows what it will do, then:

1. closes the PR, with `--comment` if given. A PR that's merged or closed already is left as it is; with no PR, this step is skipped.
2. moves the clone to the trash, like `clove rm`. Uncommitted changes are refused unless `--force`, which sends them to the trash with the clone.
3. deletes the local branch, and the remote one only if it still points at the clone's commit: if someone pushed since, it stays. The push carries a lease on that commit, so a push that lands in between still wins. `--keep-remote` leaves it.

It asks before acting; `-y` skips that, and is needed without a terminal or with `--json`. The JSON says what happened to the PR (`close`, `already_merged`, `already_closed`, `no_pr`), the remote branch (`delete`, `keep_moved`, `keep`, `absent`) and the clone. `clove restore` brings the clone and its branch back; GitHub keeps the PR's commits, and a closed PR can be reopened.

The terminal UI has it on `C`, and the app in a clone's menu as "Close PR and remove…". Both list the three steps before going ahead.

## Stop using clove on a repo

`clove deinit --all` takes clove off a repo in one command. It removes every clone (forks first, running their teardown like `clove rm`), empties the repo's trash, then deletes the golden image and clove's state for the repo. The repo leaves `clove repos`, the terminal UI and the app's sidebar, and the background service stops watching it.

It leaves the checkout, its branches and `.clove.toml` alone. `clove init` sets the repo up again from scratch.

On Linux, `clove init` on a repo whose clones live somewhere other than `clone_root` (under `/run/media`, where udisks mounted the volume) offers to move them there: it adds the `/etc/fstab` line, then runs `deinit --all` and builds the golden image again. It asks first, defaulting to no, and refuses while a clone holds work `deinit --all` would refuse to lose. Outside a terminal it only says how. See [limits](limits.md).

Before removing anything, it checks every clone. It refuses, and lists them, while a clone has uncommitted changes, commits that are on no remote and not in the base, or processes using it. Commit and push, stop what uses it, or pass `--force`. With `--force`, uncommitted changes are deleted for good (they don't go to the trash), commits stay on their local branches, and busy clones are unmounted under the processes using them.

Plain `clove deinit` still refuses while clones or trash entries exist.

The terminal UI has it on `-` (the opposite of `+`, which adds a repo), and the app as "Remove from clove…" in a repo's right-click menu in the sidebar, in the palette and at the bottom of the repo's settings. Both check the clones first, flag the ones with work that would be lost, and ask for force before going ahead.

## Shell integration

`clove shell-init --install`:

- lets `clove new`, `clove cd` and the terminal UI change your directory
- completes clone and branch names
- gives your shell each clone's environment while you're in it:
  - clove writes a `.clove-env` next to the clone's worktree, outside git, with the variables its steps use (pnpm's store, your config's `env`, `CLOVE_CLONE`, `CLOVE_ID`, `CLOVE_PORT_OFFSET`)
  - the shell loads it on `cd` and restores your variables on the way out
  - without it, a plain `pnpm i` in a clone would start an empty store and rebuild `node_modules`
  - only files clove wrote are loaded: each carries a per-user token, so a repo can't ship one

Shells without the integration can use `clove run <clone> -- <command>`.

## Plain git worktrees

Worktrees made before clove, or by an agent's `git worktree add`, show up in `clove ls` too.

- **`clove rm <path or folder name>`** removes one with `git worktree remove`, never forced. A locked or modified worktree stays, and so does a detached one holding commits on no branch.
- **`clove adopt`** turns one into a clone on the same branch, and puts it back if that fails. Ignored files in it (build output, `.env`) aren't carried over.

## Sending feedback

`clove feedback` sends a private message to clove's maintainer, who reads every one. Replies come by email, and only if you leave an address. Nothing shows up in clove.

```
clove feedback "the map is great, but I'd like to filter it by author"
clove feedback --email me@example.com "..."   # remembered for next time; --email "" forgets it
git log -1 --format=%B | clove feedback       # piped: the message is stdin
clove feedback                                # opens $EDITOR, like git commit; without one, type it in the terminal
```

The terminal UI has it on `F`: a message, an optional email, and `ctrl-t` to leave the details out. In the app, the speech bubble in the title bar, **Send feedback** in the command palette, or **Help → Send Feedback…** on macOS opens the same form. It shows the exact details text before you send, and keeps your draft if you close it.

### What is sent

Nothing goes out until you send. Then clove posts this to `https://feedback.clove.fast` with `curl`:

- your message
- your email, if you gave one
- clove's version and your OS with its version and CPU, like `macOS 26.3 arm64`
- a random install id, made the first time and kept in `~/.clove/feedback.json`. It lets the service limit how many messages one install sends (5 an hour, 20 a day) and says nothing about you
- the details, unless you turn them off (`--no-details`, the switch in the app, `ctrl-t` in the terminal UI): clove's version and where you sent from, the OS, how many repos clove manages, the git version, the disk image backend, and how many `clove doctor` machine checks pass, warn or fail, with the names of those that don't pass

No paths, repo names, branch names, environment variables or file contents are sent. `CLOVE_FEEDBACK_URL` points clove at another service, for testing one.
