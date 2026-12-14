# clove desktop

The Tauri app: a window for repos and their clones, a map of them, and a
menu-bar popover. React 19, TanStack Router and Query, Tailwind v4.

## Run it in a browser

```sh
pnpm install
pnpm dev            # http://localhost:1420
```

Outside Tauri, `lib/bridge.ts` loads `src/mock/backend.ts` instead of the
Rust commands. The mock has a few seeded repos and plays operations with the
same `op-started` / `op-event` / `op-finished` events the app gets, so every
screen works without clove installed. `?diff=<url>` makes the diff view load a
real `clove diff --json` from that URL. `?theme=light|dark` pins the theme.

`pnpm tauri dev` runs the real app against your machine.

## Checks

```sh
pnpm typecheck
pnpm lint           # biome, same paths as CI
pnpm test           # vitest: map layout and scene, fork tree, clone actions, ops, find, sessions
```

## Screenshots

With `pnpm dev` running, `pnpm screenshots` saves light and dark PNGs of each
screen to `screenshots/` (Playwright, against the mock).
`node scripts/screenshots.mjs <baseUrl> <name>` takes one.
`node scripts/screenshots.mjs --site <baseUrl>` refreshes the app shots on
clove.fast (`site/public/shots/app-*.png`); `site/scripts/tui-shots.sh` makes
the terminal UI ones from demo data.

## Where things are

- `lib/commands.ts`: every Tauri command with its argument and result types.
  `lib/api.ts` and the mock are both checked against it.
- `lib/clone-actions.ts`: what can be done to a clone (labels, icons, keys,
  when each is enabled). The list's menu and keys, the map's ring and
  inspector, the palette and the popover all render from it.
- `lib/ops.ts`: long operations, from backend events, in a store every window keeps.

## The map's words

The map draws a repo as a garlic bulb.

- **bulb**: the repo's golden image. Its layers are image generations; a new
  **skin** forms round it while it refreshes.
- **clove**: a clone, on a **stem** from the bulb (or from the clove it was
  forked from). A clove with forks folds them into its own bulb when the
  lineage is big; the badge unfolds it.
- **skin** states: **peeled** (mounted, clean), **modified** (uncommitted
  changes), **merged** (its PR merged), **bruised** (needs attention: failed
  setup, conflicts, broken), unmounted.
- **sprout**: dragging out of the bulb makes a new clone; dragging a clove
  with ⌥ makes a fork copy. Pulling a clove away until it tears **rips** it
  off, to remove it; its snapped stem **recoils**.
- **invite**: the ghost clove that peeks out of an empty bulb.
