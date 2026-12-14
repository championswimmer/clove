# Working on clove

Rules for anyone changing this repo, coding agents included.

- **Parity.** A feature lands in the CLI, the TUI and the desktop app in the same PR, as far as each allows. Shared logic goes in `clove-core`; the surfaces stay thin.
- **Docs ship with the feature.** A `feat:` PR updates the README's Features list, its section in `docs/`, and for bigger features the site (`site/src/App.tsx`). CI fails a `feat:` PR that touches none of `README.md`, `docs/` or `site/`, unless it has the `no-docs` label.
- **Comments.** None by default. Write one only for a reason the code can't show: a non-obvious why, an invariant, a platform quirk. Keep it to a few lines, and never narrate history.
- **Tests.** New behaviour comes with tests. A new command, flag or user-visible CLI behaviour also needs a step in an e2e scenario (`crates/clove-cli/tests/e2e/*.yaml`); a unit test alone isn't enough. `cargo test -p clove-cli` fails when a visible command or flag appears in no scenario (`crates/clove-cli/src/e2e_coverage.rs`). Before pushing: `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`; in `apps/desktop`, `pnpm typecheck`, `pnpm lint`, `pnpm test`.
- **Commits and PR titles** use conventional prefixes (`feat:`, `fix:`, `refactor:`, `docs:`, `test:`, `build:`, `chore:`), with an optional scope like `feat(desktop):`.
