# Cleaning up merged clones

[← README](../README.md)

`clove prune` asks GitHub (through `gh`) for each clone's pull request.

- **A clone goes when** its PR is merged, its tip is the commit GitHub merged (or one the PR contains), and it has no uncommitted changes. That catches squash merges, which `git branch --merged` misses.
- **A clone is kept, and listed for review,** if it has commits after the merge or local edits. So is any branch without a PR.
- It lists first and asks; `--apply` skips the question.
- **A merged clone something still has open is kept,** and cleanup says who: the process, the app it runs in and its folder, as in "a Ghostty terminal is open in it (zsh, pid 4120, in packages/api)". Close it and clean up again, or force remove it (`clove rm --force <name>`, `f` in the terminal UI's cleanup, **Force remove** in the app): it unmounts anyway, and a shell inside is left in a folder that no longer exists.

With `prune.auto` on (off by default), the service prunes on its own:

- only clones proven merged and clean, that git has been quiet in for an hour
- never plain git worktrees
- nothing at all when GitHub can't be asked
- a clone something still has open is removed as soon as it's free

```toml
[prune]
auto = true
```

**Every removal is recorded,** whether by hand, by prune or by the service. `clove log` shows what went, when, by what and why, plus `clove restore <name>` while the clone is in the trash, or the `git branch` command that brings a deleted branch back. A command on a removed clone says what happened to it.

## The trash

Removing a clone (`clove rm`, `clove prune`, auto-prune, the agents' worktree hooks, the TUI and the app) moves it to the trash instead of deleting it. Its files stay as they were, uncommitted and ignored ones included, and so do git's index and its checkpoints. So `clove rm --force` on a clone with uncommitted changes loses nothing until the entry expires; `--purge` or `trash.keep = "0"` deletes them at once.

```
clove trash                      # name, when it went, how, its branch, the disk it holds
clove restore feat-login         # back at its path, registered with git, on its branch
clove restore feat-login --as feat-login-2   # when a new clone took the name
clove trash empty                # delete everything in it for good (--older-than 2d, or name entries)
clove rm --purge feat-login      # skip the trash
```

- **Nothing is copied.** On macOS the clone's disk image file and its checkpoints' images are renamed into `~/.clove/repos/<repo>/trash/`; on Linux its btrfs subvolume and checkpoint snapshots are renamed inside the repo's volume. Removing and restoring take about as long as unmounting and mounting.
- **The git side.** The worktree registration moves out of `.git/worktrees` (so `git worktree list` stays clean) and comes back on restore. If the removal deleted the branch, restore recreates it at the clone's commit; if the branch moved since or is checked out elsewhere, the clone comes back detached at that commit and says so. A `refs/clove/trash/<id>` ref keeps the commit from git's gc meanwhile.
- **Restore refuses when the name is taken** by a clone made since, and offers `--as <new-name>`. A restored clone gets its old port slot back when no clone took it.
- **Entries expire** after `trash.keep` (a day by default): `clove gc` and the background service delete them. `trash.keep = "0"` turns the trash off, so removals delete at once, as before.
- **The trash never fills the disk.** When the disk holding clones has less free space than `trash.min_free` (by default 10% of the disk, at most 50 GiB; set a size like `"20G"`, a share like `"5%"`, or `"0"` to turn it off), the oldest entries go first, on the next removal, `clove gc` or service tick. `clove status` and `clove doctor` show what the trash holds.
- In the terminal UI and the desktop app, a removal's notice has an Undo, and the trash has its own view with restore, delete and empty.

```toml
[trash]
keep = "3d"
```
