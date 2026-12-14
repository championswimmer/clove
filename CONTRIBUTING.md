# Contributing

[← README](README.md)

## Build and test

| Surface | Run | Check |
|---|---|---|
| CLI | `cargo run -p clove-cli -- <args>` | `cargo test -p clove-cli`, `CLOVE_E2E=1 cargo test -p clove-cli --test e2e` ([YAML scenarios](crates/clove-cli/tests/e2e/README.md)), `scripts/smoke.zsh` |
| TUI | `cargo run -p clove-cli -- tui` | `cargo test -p clove-tui` (insta snapshots in `crates/clove-tui/src/snapshots`) |
| Core | | `CLOVE_SERVICE_DRY_RUN=1 cargo test -p clove-core` |
| App in a browser, against the mock | `cd apps/desktop && pnpm install && pnpm dev` | `pnpm exec tsc --noEmit && pnpm lint && pnpm test` |
| App against your machine | `cd apps/desktop && pnpm tauri dev` | in `src-tauri`: `cargo fmt --check && cargo clippy --all-targets -- -D warnings` |
| Site | `cd site && pnpm install && pnpm dev` | `pnpm typecheck && pnpm lint && pnpm build` |

Before a PR, the same gates as CI:

```
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
CLOVE_SERVICE_DRY_RUN=1 cargo test --workspace
```

Every visible command and flag must appear in some e2e scenario. `cargo test -p clove-cli` checks it without mounting anything (`crates/clove-cli/src/e2e_coverage.rs`): it reads every `run`, `sh` and `spawn` step, parses each `clove ...` call with the real clap definitions, and fails naming what no scenario covers. A new command or flag ships with a step that uses it and checks what it does, not only that it exits 0. The few that can't be driven (`tui`) are listed in `UNTESTED` with a reason.

`docs/reference/` is generated from the clap definitions in `crates/clove-cli/src/args.rs` and the config descriptors (`FIELDS`, `STEP_FIELDS`) in `crates/clove-core/src/config.rs`. After changing a command, flag or setting, regenerate it and commit the result; CI fails while it is stale:

```
CLOVE_BLESS=1 cargo test -p clove-cli reference
```

`CLOVE_NO_AGENT_HOOKS=1` keeps dev runs away from your agents' files. Tests that touch agent or shell files use a temp home, never yours.

## Code style

The full rules (parity, docs, tests) are in [AGENTS.md](AGENTS.md).

- No comments by default. Write one only for a why that the code can't show, an invariant, or a platform quirk, in 1 to 5 lines. Doc comments on public items follow the same rule.
- Commits and PR titles use [Conventional Commits](https://www.conventionalcommits.org): `feat(agents): ...`, `fix(core): ...`, `refactor: ...`, `docs: ...`.

## Adding things

Each list below is every file the change touches. The completeness tests (`crates/clove-core/tests/registry.rs`, the toolchain tests in `toolchains.rs`, `apps/desktop/src/lib/registry.test.ts`) fail CI when one is missing.

### A toolchain

1. `crates/clove-core/src/toolchains.rs`: a `Toolchain` in `TOOLCHAINS`, and a fixture in its tests' `FIXTURES`.
2. `docs/configuration.md`: its id in the `tool` list.
3. `README.md`: its name in "Detects your toolchain".

### An agent

Everything about an agent is its entry in `AGENTS` (`crates/clove-core/src/agents.rs`): id, label, TUI glyph, icon id, the files `clove agents install` manages (`Integration`), and its session source.

For the install integration:

1. `agents.rs`: an `Integration` with its folder, when it's present, and its `Managed` files (skill, instructions block, JSON hooks, a whole plugin file). A new Claude Code hook is one more `Hook` in its list.
2. A plugin body, if any, in `crates/clove-core/src/plugins/<id>.js`, starting with `// Managed by clove `.
3. `docs/agents.md`: a `## <label>` section. `README.md` and `site/src/App.tsx` name the agents `clove agents install` teaches.
4. `CLOVE_BLESS=1 cargo test -p clove-core agents::` if the pinned install output (`src/testdata/agents-install.txt`) changes on purpose.

For sessions:

1. `crates/clove-core/src/sessions/<id>.rs` with a `SOURCE`, its module in `sessions/mod.rs`, and `sessions: Some(&...::SOURCE)` in the agent's entry.
2. `glyph` and `icon` in the entry.
3. `apps/desktop/src/assets/agents/<icon>.svg`, unmodified, from the agent's official press or brand page, with a row in `SOURCES.md` saying where it came from. A style tweak (mono, scale) goes in `apps/desktop/src/lib/agent-marks.ts`.
4. `docs/commands.md`: a row in the sessions table. `README.md` and `site/src/App.tsx` list the agents whose logs clove reads.
5. `CLOVE_BLESS=1 cargo test -p clove-core --test registry` to update `apps/desktop/src/lib/registry.json`.

### An "open with" app

1. `crates/clove-core/src/open_with.rs`: an `App` in `APPS` (id, label, kind, macOS bundle name, Linux commands). A terminal that takes its working directory or a command differently needs a case in `terminal()`.
2. `CLOVE_BLESS=1 cargo test -p clove-core --test registry`.
3. `apps/desktop/src/lib/types.ts` (`AppId`) and `apps/desktop/src/lib/prefs.ts` (`APP_LABELS`, and `EDITORS` or `TERMINALS`).

### A storage backend

1. `crates/clove-core/src/backend/<name>.rs`: a type that implements `Store`.
2. `crates/clove-core/src/backend/mod.rs`: a `Backend` variant, wired in `store()`, `file_name()` and, if the OS picks it, `detect()`.
3. `docs/internals.md`: how it lays out the golden image and clones.
