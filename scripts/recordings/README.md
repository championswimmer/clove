# CLI recordings

Four short clips of the CLI, recorded in CI on a btrfs runner:

| Clip | Shows |
|---|---|
| `new` | `clove new feat/login` with its live step timings, then `npm test` in the clone |
| `checkpoint` | `clove checkpoint`, `rm -rf src`, then `clove rewind` brings it back |
| `trash` | `clove rm`, `clove trash`, `clove restore` |
| `ls` | `clove ls` and `clove ps --all` with a dev server running in a clone |

Each one ends up in `site/public/casts/` as a GIF (`<clip>.gif`, for the README) and an asciinema cast (`<clip>.cast`, for asciinema-player on the site).

## How it works

`play.sh <clip>` builds a throwaway `acme-web` repo under `/tmp/clove-demo-*` with its own `HOME`, `CLOVE_HOME` and `CLOVE_NO_SERVICE=1`, as the e2e tests do. It runs `clove init` and whatever the clip needs off camera, clears the screen, then types each command at a steady speed and runs it.

The `.tape` files hide the setup, wait for the first prompt and record until `play.sh` prints a concealed end marker. `settings.tape` holds the look: Catppuccin Mocha, JetBrains Mono 16, 100x26. vhs can't write asciinema casts, so `record.sh` plays the same script again under `asciinema rec` and `trim-cast.py` cuts the setup from the start of the cast.

## Re-recording

`play.sh` mounts btrfs images, so record in CI rather than on a laptop:

```
gh workflow run recordings.yml --ref <branch>
gh run download <run-id> -D /tmp/casts
cp /tmp/casts/cast-*/* site/public/casts/
```

The workflow also runs on each published release. On a Linux machine with btrfs and passwordless `sudo`, `cargo build --release -p clove-cli && scripts/recordings/record.sh new` records one clip locally (it needs vhs, ttyd, ffmpeg, gifsicle and asciinema).

To change a clip, edit its scene at the bottom of `play.sh` (the `run "<command>" <seconds to hold>` lines) and its setup in `prep`.
