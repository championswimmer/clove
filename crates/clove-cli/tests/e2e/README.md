# CLI end-to-end scenarios

Each `*.yaml` here is one test that drives the built `clove` binary against
real disk images (macOS) or a btrfs pool (Linux). The runner is
`../e2e.rs`. Adding or changing a scenario means editing YAML only.

```
CLOVE_E2E=1 cargo test -p clove-cli --test e2e            # all of them, in parallel
CLOVE_E2E=1 cargo test -p clove-cli --test e2e -- update  # names containing "update"
```

Without `CLOVE_E2E=1` they show as ignored, so `cargo test --workspace`
mounts nothing. Linux needs `btrfs-progs`, the btrfs module and passwordless
`sudo` (or the `/etc/fstab` line `clove init` prints).

Every scenario gets its own temp dir with a fresh `HOME`, git identity and
`CLOVE_NO_SERVICE=1`, and starts from a clean environment: nothing of yours
(`~/.claude`, `~/.codex`, rc files, `~/.clove`) is read or written. At the end
the runner kills what the scenario spawned and unmounts everything under the
temp dir, and the test fails if something is still mounted.

## A scenario

```yaml
about: one line on what it covers
os: [macos, linux]       # optional; elsewhere the test is skipped
fixture: basic           # from fixtures.yaml
env: { CLOVE_SESSIONS_DAYS: "3650" }   # optional; "" unsets a default
bin:                     # optional scripts put first on PATH, e.g. a fake gh
  gh: |
    #!/bin/sh
    ...
steps:
  - run: clove new feat/x --json
    capture: { x: path }               # ${x} = .path of the JSON on stdout
  - sh: echo hi > hi.txt               # same as run; reads as setup
    in: ${x}                           # cwd, default ${repo}
  - run: clove rm feat-x --json
    expect: { exit: 1, json: { error: "~uncommitted changes" } }
```

`run` and `sh` go through `/bin/sh -c` with `clove` on PATH. Stdin is empty
unless `stdin:` gives text. A step times out after 3 minutes.

Other step kinds:

- `write: { path, content }` writes a file (relative to `in`).
- `spawn: sleep 300` with `as: name` starts a background process in `in` and
  sets `${name_pid}`. `kill: name` stops it.

Per step, `name:` labels it in failures, `os:` limits it to one system,
`env:` adds variables, and `retry: 30` reruns it for up to 30 seconds until
`expect` holds.

## expect

| key | checks |
|---|---|
| `exit` | exit code, default 0 |
| `json` | stdout parses as JSON and contains this (below) |
| `not_json` | stdout JSON does not contain this |
| `stdout`, `stderr` | each text appears |
| `not_stdout` | none of these appear |
| `exist`, `absent` | paths, relative to `in` |
| `contains` | `{ path: text }`, the file holds the text |

JSON matching is by subset. An object needs only the keys given, and a list
needs each expected item to match some item in it, in any order. `[]` means
empty. `"~text"` matches a string containing `text`, and `"*"` matches any
value but null. Write `null` to require null or a missing key.

## Variables

`${tmp}`, `${home}`, `${repo}` (the managed checkout), `${seed}` (a second
checkout that pushes to origin, standing in for teammates), `${origin}` (the
bare repo), `${clones}` (`${repo}.clove`), `${os}`, plus captures and
`${<spawn>_pid}`. `capture: { v: a.0.b }` follows keys and list indexes;
`capture: { v: $stdout }` takes the trimmed stdout. A lowercase `${name}`
that isn't defined is an error; any other `${...}` is left to the shell.

## When a step fails

The failure names the scenario file, the step, the command and its folder,
what was expected and what differed (`at $.0.update.result: expected
"conflict", got "updated"`), then stdout, stderr and the steps that ran
before it.

## Coverage

`cargo test -p clove-cli` (no `CLOVE_E2E` needed) fails when a visible
command or flag appears in no scenario. The check is
`../../src/e2e_coverage.rs`: it takes every `run`, `sh` and `spawn` line,
finds each `clove` call (`${tmp}/x/bin/clove` too, and calls after `&&`, `|`
or inside `$(...)`), parses it with clove's own clap definitions and records
the command path (`clove service install`) and the flags given, aliases
included. A new command or flag needs a step here that uses it and checks
the result. Its `UNTESTED` list holds what no scenario can drive, with a
reason; it fails when an entry gets covered, so the list only shrinks.

Things that need the outside world run against fakes on PATH (`bin:`):
`gh` for `prs` and `prune`, `brew`, `curl` and `pgrep` for `upgrade`, an
agent (`claude`) for `update --resolve`. `$EDITOR` covers `config --edit`.

## Not covered

- `pr:N` and anything reading a real pull request: they need GitHub. `prune` and
  `prs` run against a fake `gh` instead.
- `service` on Linux: systemd units have no dry run and would reach the
  user's real systemd manager. macOS runs it with `CLOVE_SERVICE_DRY_RUN=1`.
- `tui`: it needs a terminal.
