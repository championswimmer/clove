# Staying fresh

[← README](../README.md)

The golden image is a recipe, not a snapshot of your checkout: the base branch, plus the files listed in `copy`, plus the `warm` steps.

- **Refresh is incremental.** `clove refresh` clones the current golden image, checks out the latest base and reruns only the warm steps whose `watch` paths or definition changed. ~4s on the monorepo above when nothing relevant changed. `--full` reruns everything.
- **Stale means a new clone would redo work.**
  - The image is stale once a step's inputs changed on the base, because a new clone would rerun that step. `clove status` names it, e.g. `build-deps inputs changed in 3 commits`.
  - Dozens of commits behind with no step inputs touched is still fresh.
  - `max_age` and `max_behind` are a safety net.
- **Stale images refresh themselves.** `clove new` starts a background refresh when it finds the image stale, without waiting for it.
- **The service follows your pulls.** `clove service install` adds two launchd agents on macOS, or systemd user units on Linux:
  - one remounts clones at login
  - one runs `clove refresh --all-repos --if-stale --prs` whenever git rewrites a repo's `FETCH_HEAD` (any fetch or pull in the main checkout), and every 4h otherwise, which also checks clones' PRs. A fresh repo costs at most one `git fetch`.
- **A running refresh shows everywhere, step by step.** Whoever runs it (the service, another terminal, the app), `clove status`, the terminal UI and the app list every step it plans, in build order: done with its time, unchanged since an earlier generation, running with a live timer, still to come, failed or cancelled, under "step 12 of 31".
  - `clove refresh --follow` attaches to a refresh another process runs and shows its steps as they go, with the running step's latest output line, until it ends. It exits 1 when the refresh fails or is cancelled.
  - In the terminal UI, `l` with a background refresh running opens its steps and log. In the app, the golden image card and the map's drawer show the step list and a "Show log" disclosure; the map's bulb says `refreshing · 12/31 · warm deps`.
  - The refresh keeps three files in the repo's state folder (`~/.clove/repos/<id>/`): `refresh.lock` (its pid, command and current step, counted only while the lock is held), `refresh-progress.json` (every step and its state; the last refresh's once it ends) and `refresh-last.log` (the lines `clove refresh` prints, step output included). `clove status --json` carries the steps under `refresh.steps`.
- **A second refresh follows the first.** It says it is waiting and on which step the other one is, instead of sitting silent. When the other one leaves the image fresh, it finishes there; when the other one is cancelled, it stops too.
- **Any refresh can be cancelled.** `clove refresh --cancel`, `x` in the terminal UI, Cancel in the app, or Ctrl-C in the terminal that runs it. clove stops the warm step's whole process group (SIGTERM, then SIGKILL after 3s), drops the half-built generation and releases the lock; the current image keeps serving clones. Auto refresh (the service, `clove new`) then leaves the repo alone until the base moves; `clove refresh` runs it at once.
- **Refreshing never touches existing clones.** The next generation is built next to the current one and swapped in atomically. `clove new` doesn't wait for it: a clone made meanwhile comes from the current generation, and `new` says so. A refresh killed midway leaves the current generation as it was; `clove gc --apply` deletes its half-built one.
- **Clones catch up with `clove setup`.** After a pull or rebase in a clone, it copies your local files again and reruns only the setup steps whose inputs changed.
