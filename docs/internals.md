# Internals

[← README](../README.md)

## macOS: one APFS volume per clone

The golden image is an APFS volume in a disk image file. `clove new`:

1. copies the image *file* with `clonefile(2)`: one syscall whatever is inside, and no disk used until something is written
2. mounts the copy as its own volume (~0.7s)
3. registers the worktree and runs the changed steps

On the monorepo above: ~1.1s and ~6 MB of disk per clone. `clove init` took ~1m20s, once.

**The spare.** Mounting is most of that time, so clove keeps one clone per repo made and mounted ahead of time at `<repo>.clove/.clove-spare`. `clove new` renames its image and mount point into place, which macOS allows while mounted, then makes the next spare in the background. A spare from an older golden image, or one unmounted by a reboot, is never used: `clove new` mounts as above, and the next refill or `clove gc` removes it. On the monorepo, this brings `clove new` to ~0.3s. `spare = false` turns it off.

## Linux: one btrfs volume per repo

- Each repo has one btrfs image file, mounted once.
- The golden worktree is a subvolume in it, and a clone is a snapshot of that subvolume, so there's no mount per clone.
- On a ~185k-file golden: the snapshot takes ~8 ms, and the first `git status` in the clone ~50 ms, with no rehash.

## Layout on disk

```
~/.clove/repos/<repo>-<hash>/
  golden/current -> gen-N        the golden image, HEAD and index snapshot, meta.json
  clones/<name>/                 each clone's image and meta.json
  spare/                         the spare's image and spare.json (macOS)
  trash/<id>/                    a removed clone: entry.json, and its state folder (image and checkpoints) as clone/
  history.jsonl                  what clove removed (clove log)
<repo parent>/<repo>.clove/<name>/<repo>   where a clone is mounted
```

- The worktree sits one level inside the volume, so the volume's own files stay out of `git status` and the folder keeps the repo's name.
- On Linux, `~/.clove/repos/<repo>-<hash>/pool.btrfs` is the repo's one image, mounted at `<repo>.clove` (or where udisks put it, recorded in `mount` next to it). Inside it:
  - `.clove-golden/` is the golden worktree
  - `.clove-gens/gen-N` are its read-only snapshots
  - `<name>/<repo>` is each clone
  - `.clove-trash/<id>` is a removed clone's subvolume, renamed there until it is restored or purged
  - `.clove-checkpoints/<name>/<id>` are a clone's checkpoints, and `.clove-trash-checkpoints/<id>` a removed clone's

## Locks

Every lock is an advisory `flock(2)` on a file under `~/.clove`, so a process that dies lets go of its locks.

- **`lock`**: which clones exist and which golden generation is current. Held only for the change itself, never across a checkout or setup steps: by `new` and `fork` while they reserve the name and copy the image, `rm` while it moves the clone to the trash or deletes it, `restore` and trash purges, `rename`, checkpoints and rewind, `gc --apply`, the spare fill, and the refresh's generation swap. The refresh deletes the old generation after letting go, and `gc` without `--apply` only lists, so it doesn't take it.
  - The holder writes its pid and command into the file. `new`, `fork` and `rm` say who they wait for after a second, and every 15s after that; `new --json` says it on stderr.
- **`refresh.lock`**: the golden image while `init`, `refresh` or `deinit` rebuilds or drops it, held for the whole run. Never waited for while holding `lock`. Its holder writes its pid, command and current step into it, for `status`. A cancel writes the holder's pid to `refresh.cancel`, which the build polls between steps and while a warm step runs; `refresh.cancelled` records the base commit a cancelled build was at, so auto refresh waits for it to move. `gc` resets a stuck golden mount, or deletes a generation newer than the current one, only if it can take this one.
- **`clones/<name>/creating.lock`**: a clone being made. `new` and `fork` take it under `lock` when they reserve the name and hold it until `meta.json` is written. `gc` leaves a clone folder alone while it is held; a folder with no `meta.json` and this lock free is a leftover.
- **`spare/fill.lock`**: one spare fill at a time.
- **`remove-pending.lock`**: one waiter per repo for clones `rm` marked to go once free.
- **`~/.clove/service-sync.lock`**: one `clove service sync` at a time.

## The trash

A trash entry's pieces move in a fixed order, each step checking what is where: the git registration (to `.git/clove-trash/<id>`), then the storage (Linux: the subvolume to `.clove-trash/<id>` and the clone's `.clove-checkpoints/<name>` folder to `.clove-trash-checkpoints/<id>`), then the state folder (to `trash/<id>/clone`, which on macOS carries the checkpoint images). Checkpoint refs move to `refs/clove/trash-checkpoints/<id>/` and back, under the restored name. Moving the state folder commits the removal; a restore moves them back the other way, with the state folder last again, after marking the entry `restoring`. A failure puts back what moved; a process killed midway is finished or undone by the next restore or `clove gc --apply`. Purging deletes only the entry's own folder, registration, subvolumes and refs.
