# Configuration

[← README](../README.md)

Every key with its type and default: [configuration reference](reference/configuration.md).

- **clove detects steps from the repo**, per directory:
  - environments: mise, direnv (including nix-direnv's cache)
  - JavaScript: pnpm, bun, yarn, npm or deno (the first lockfile found, in that order)
  - Python: uv, Poetry or PDM (likewise)
  - Ruby (Bundler), PHP (Composer), Go, Gradle or Maven (with a wrapper, or `mvn` installed), .NET (`packages.lock.json`), Dart or Flutter, Elixir (Mix), SwiftPM, CocoaPods, Zig
  - Rust builds: cargo. The golden image runs `cargo build --workspace --all-targets`, then `cargo build` and `cargo test --no-run`, so the builds and tests you run in a clone start from a warm `target/`. Each clone's `target/` is pointed at the clone's own files, so cargo rebuilds only what changed there.
- Anything else (codegen, a build) is a step you add. `clove suggest` proposes some, from what agents ran by hand in your clones. → [Setup suggestions](suggestions.md)
- `clove config` shows what it found, where each step comes from (detected, configured, added, or an override of a detected one) and which nested projects it left out; `clove config --write` saves the steps to `.clove.toml` so the team gets the same setup.
- **Run order:** environments, then installs kind by kind with JavaScript last, then builds. JavaScript goes last because a JS project can import what another package manager puts in the tree: Phoenix assets import `deps/phoenix` from `mix deps.get`, Laravel assets read `vendor/` from Composer.

```toml
base = "origin/main"

[[step]]
name = "pnpm"
warm = "pnpm install --frozen-lockfile"                 # in the golden image, on init/refresh
setup = "pnpm install --prefer-offline --frozen-lockfile" # in each new clone...
watch = ["pnpm-lock.yaml", "pnpm-workspace.yaml"]       # ...only if these changed

[[step]]
name = "api-deps"
warm = "cd api && uv sync --frozen"
setup = "cd api && uv sync --frozen"
watch = ["api/uv.lock"]
tool = "uv"                                             # optional, see below

[[step]]
name = "codegen"
warm = "make generate"
setup = "make generate"
watch = ["proto/"]
```

**Nested projects** with their own lockfile (a `site/`, a Tauri app, a monorepo's packages kept outside its workspace, a frontend seven levels down with `--ignore-workspace`) are warmed too, at any depth:

- **Which lockfiles count:** ones git tracks and doesn't ignore. Git's index is the walk, so untracked copies, other worktrees and submodules' contents are never seen, and every `.gitignore` applies. Lockfiles below a dir named like a sample, a copy or build output are skipped: `node_modules`, `vendor`, `third_party`, `target`, `dist`, `.venv`, `fixtures`, `__fixtures__`, `testdata`, `test`, `tests`, `__tests__`, `__mocks__`, `__snapshots__`, `examples`, `samples`, `templates`, `scaffolds` and a few spellings of each.
- **Workspace members are left to their workspace.** A lockfile in a dir that a parent project's workspace lists as a member (pnpm's `pnpm-workspace.yaml`, `workspaces` in `package.json` for npm, yarn and bun, uv's `[tool.uv.workspace]`, `go.work`, cargo's `[workspace]`) is a stray: the parent's install covers it, and installing it again can rerun the root's scripts. A project outside the globs, or excluded with `!`, keeps its own step; for pnpm, one below a `pnpm-workspace.yaml` with no workspace file of its own installs with `--ignore-workspace`, since a plain `pnpm install` there would install the parent workspace.
- **Dependency installs** (everything above but environments and cargo): up to `nested_installs` per kind (JavaScript, Python, Go, JVM, ...), 25 by default. Clones share them, and each reruns only when its own lockfile changes. A kind with more nested projects than the limit gets none of them installed, rather than an arbitrary few, and the other kinds are unaffected. Nothing goes silently: `clove init`, `clove config`, `clove status`, `clove doctor`, the terminal UI's settings and the app's settings list every project left out, and why. Raise the limit, or add steps for the ones you work on. `0` turns nested installs off.
- **Rust builds** (cargo): up to 3, since compiling is the costly part.
- **Lockfiles pnpm can't read are left out.** pnpm 9 and later read lockfile v9 only, so a nested project with an older `pnpm-lock.yaml` (pnpm 8 wrote v6) could only fail its install. clove reads the pnpm version from `packageManager` in the project's `package.json`, then the repo root's, and leaves such a project out with the others, saying why. With no `packageManager`, it installs them anyway.
- **A nested project that fails to warm doesn't fail the image.** When a step clove detected for a nested project fails in `clove init` or `clove refresh`, the golden image is built without it: the error shows as a warning, the next refresh tries it again, and `clove status`, `clove doctor`, the terminal UI and the app say which ones failed until one passes. Clones lack that project's dependencies; their setup reruns it when its lockfile changes, and a failed setup step only warns, as always. Your own `[[step]]`s and `[[add_step]]`s (an override of a detected step included) and the root's install still fail the build. To leave a dead project out, add an `[[add_step]]` with its step's name and no commands.

```toml
nested_installs = 40
```

**Local-only files** like `.env` or `.envrc.local` never reach a fresh checkout. clove:

- detects the ones git ignores (`**/.env`, `**/.env.*`, `**/.envrc`, `**/.envrc.local`, `**/.dev.vars`)
- copies them into the golden image before warming, so codegen can read them
- copies them again into each new clone, so it gets their current contents

A tracked `.envrc` comes with the checkout; one git ignores (say through a global `core.excludesFile`) is copied like the others, and the detected direnv steps allow it in the image and each clone.

List them yourself to override. Setting `copy` replaces the default patterns, so list the ones you still want too. A `copy` that leaves out an untracked root `.envrc` drops the detected direnv steps, which could only fail without it. `clove init`, `clove config`, `clove doctor`, the terminal UI's settings and the app's settings say so; add `.envrc` to `copy` to get them back.

```toml
copy = [".env", "**/.envrc", "apps/*/.env.local", "config/dev.secrets.json"]

[refresh]
auto = true        # refresh in the background when `clove new` finds the image stale
max_age = "24h"     # safety net; steps' watch paths are the main signal
max_behind = 100   # commits

spare = true       # macOS: keep one clone mounted ahead of time, so `clove new` skips the mount

[prune]
auto = false       # the service removes merged, clean, idle clones; `clove log` lists them
# min_age = "24h"  # keep a merged clone until it is this old (from creation); "0", the default, prunes at any age

[mount]
idle_after = "0"   # macOS: "12h" unmounts clones nothing uses after 12h quiet; they mount again on use

[trash]
keep = "1d"        # removed clones stay restorable (`clove restore`) this long; "0" deletes at once
# min_free = "20G" # below this free space the oldest trash goes early: a size, a share ("5%"), or "0" for never;
                   # unset, 10% of the disk, at most 50G

[update]
strategy = "rebase"  # how `clove update` brings a clone onto the base: rebase or merge
resolver = "claude"  # offered on conflicts, run in the clone with a prompt; "off" turns it off
autostash = false    # true: set uncommitted changes aside and reapply them after, as with --autostash; personal, see below

[agents]
auto_update = true   # after an upgrade, refresh what `clove agents install` wrote; read from ~/.config/clove/config.toml only
```

- Steps run inside the repo's environment (`direnv exec` or `mise exec`).
- `[[step]]` replaces the detected steps; `[[add_step]]` appends to them. An `[[add_step]]` named like a detected step (or one from `[[step]]`, or an `[[add_step]]` in an earlier layer) replaces that step in its place, so it keeps its turn in the run order. `clove config` marks it `overrides`. An `[[add_step]]` under another name that runs a detected step's tool in that step's directory (`cd <dir> && pnpm install`) doesn't replace it, so both run; `clove config`, the terminal UI and the app flag it and name the detected step to rename it to. For example, to build only the default crate instead of every target:

  ```toml
  [[add_step]]
  name = "cargo"          # the detected step's name
  warm = "cargo build"
  ```
- `tool` names the toolchain a step runs: `mise`, `direnv`, `pnpm`, `bun`, `yarn`, `npm`, `deno`, `uv`, `poetry`, `pdm`, `bundler`, `composer`, `go`, `gradle`, `maven`, `dotnet`, `flutter`, `dart`, `mix`, `swiftpm`, `cocoapods`, `zig` or `cargo`. Detected steps have it. It makes `clove doctor` check the tool is on PATH and applies what clove does for it: pnpm's shared store, Poetry's in-project venv, moving Python venvs into each clone before setup. Left out, it comes from the step's name for the original eight (`uv`, `uv-api`) or, for pnpm, from a command that runs it. `clove doctor` flags an id it doesn't know.
- Settings layer in this order, last wins:
  1. `~/.config/clove/config.toml`: personal defaults for every repo
  2. `.clove.toml` in the repo: shared with the team
  3. `~/.config/clove/repos/<repo>.toml`: personal overrides for one repo
- `update.autostash` is personal: only files 1 and 3 set it. Agents run `clove update` without a person to ask, so a team setting would quietly stash and replay everyone's uncommitted work, theirs included. clove ignores it in `.clove.toml` (`clove config` says so), and `clove config set update.autostash ... --layer team` refuses.

`clone_root` sets where a repo's clones live, `{repo_parent}/{repo}.clove` by default (`~/src/app.clove` for `~/src/app`). To keep every repo's clones under one folder, give each repo a name of its own there. `{repo}` alone clashes when two repos share a folder name:

```toml
# ~/.config/clove/config.toml
clone_root = "~/.clove/{repo_parent_slug}-{repo}"  # ~/work/app → ~/.clove/work-app
# clone_root = "~/.clove/{repo_id}"                # → ~/.clove/app-1a2b3c4d, as in ~/.clove/repos
```

`{repo_parent_slug}` is the parent folder's path from `~` (or from `/` outside it), lowercased, with other characters than letters, digits, `.` and `_` turned into `-`. `{repo_id}` is the repo's name plus a hash of its path, the same id as its state folder. Both change if the repo moves, as `{repo_parent}` does.

By default each worktree lives in `<clone_root>/<name>/<repo>`. Set `flat_worktree = true` to skip the last folder for new clones and forks. With `clone_root = "~/.worktrees/{repo}"`, running `clove new feat/x` in `app` then puts the checkout at `~/.worktrees/app/feat-x`. Existing clones keep their layout.

Set `clone_root` before the first build. `clove init` shows where clones will go and how to change it first (`clove config set clone_root <dir>`), and the setup preview in the app ("Live in", with a folder picker) and the terminal UI (`l`) edit it in place. All three save it to your config for this repo, `~/.config/clove/repos/<repo>.toml`, and on Linux refuse a folder the volume would mount over. For a repo already set up, recreate its clones (`clove deinit --all`, then `clove init`); on Linux, `clove init` in a terminal, the TUI and the app offer to do it. On Linux the folder must be empty (the repo's volume mounts over it), and without an `/etc/fstab` line clones land under `/run/media` instead; see [limits](limits.md).

For example, a monorepo whose workspace libraries must be built before the app typechecks:

```toml
# ~/.config/clove/repos/app.toml
[[add_step]]
name = "build-deps"
warm = "pnpm run build-deps"
setup = "pnpm run build-deps"
watch = ["packages/shared", "packages/ui", "pnpm-lock.yaml"]
```

## Clone identity and teardown

Every command clove runs in a clone (setup and teardown steps, `clove run`) gets:

| Variable | Value |
|---|---|
| `CLOVE_CLONE` | the clone's name, e.g. `feat-login` |
| `CLOVE_ID` | a random 8-hex id, e.g. `3fa2c91b`, that never changes |
| `CLOVE_PATH` | its worktree |
| `CLOVE_REPO` | the repo's name |
| `CLOVE_BRANCH` | its branch; empty when detached |
| `CLOVE_PORT_OFFSET` | its slot times 10: `10`, `20`, ... |

- **The port offset** comes from a slot each clone gets when it's made: the lowest one free among the repo's clones, from 1, so the main checkout keeps offset 0. It stays with the clone, renames included, and frees up when the clone is removed. Add it to your dev servers' ports: `PORT=$((3000 + CLOVE_PORT_OFFSET))`.
- **The id** is made with the clone and kept for its whole life: `clove rename`, the trash and `clove restore` (`--as` too) don't change it, while `CLOVE_CLONE` follows the name. Clones made before it existed get one the next time clove uses them. Name anything that has to outlive a rename after the id, not the name.
- **Warm steps** run in the golden image, not a clone: they get `CLOVE_PATH` and `CLOVE_REPO` only.
- **In your shell:** the shell integration loads them on `cd` (all but `CLOVE_BRANCH`, which a checkout can change). Elsewhere, or for the branch, `eval "$(clove env)"` inside a clone, or `clove env <clone> --json`.

A step's `teardown` runs in the clone before it's removed, by `clove rm`, prune, cleanup, the service's auto-prune, the terminal UI or the app. Pair it with the `setup` that started what it stops:

```toml
[[add_step]]
name = "services"
setup = "docker compose -p clove-$CLOVE_ID up -d"
teardown = "docker compose -p clove-$CLOVE_ID down -v"
```

The project is named after `CLOVE_ID` rather than `CLOVE_CLONE`: after `clove rename feat-login login`, a `-p clove-$CLOVE_CLONE` teardown would look for `clove-login`, miss the `clove-feat-login` containers and leave them running.

- Teardowns run last step first, with the clone mounted and its environment set; output streams and lands in `~/.clove/repos/<id>/logs/<clone>-teardown-<step>.log`.
- They run before clove waits on processes using the clone, since a container with it bind-mounted may be one of them.
- A failing teardown is a warning, and the removal goes on. `clove rm --strict-teardown` keeps the clone instead (every teardown has still run); `--no-teardown`, or unticking it in the terminal UI or the app, skips them.
- A teardown change doesn't make the golden image stale.
