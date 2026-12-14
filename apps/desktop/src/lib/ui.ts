// Which global dialogs are open. Kept outside React so keyboard shortcuts,
// the command palette and backend events can all open them.

import { useSyncExternalStore } from "react";
import type { CloneInfo, OtherWorktree } from "./types";

export type UiState = {
  palette: boolean;
  newClone: { root: string | null; branch?: string } | null;
  addRepo: boolean;
  /**
   * Remove one clone, or several picked in the list. `forks`: the clone's
   * forks (deepest first), offered as "Also remove N forks".
   */
  remove: { root: string; clones: CloneInfo[]; forks?: CloneInfo[] } | null;
  rename: { root: string; clone: CloneInfo } | null;
  /** Close a clone's PR, then remove it and its branches (`clove close`). */
  close: { root: string; clone: CloneInfo } | null;
  /** Remove plain git worktrees (one, or several picked). */
  removeWorktree: { root: string; worktrees: OtherWorktree[] } | null;
  /** Turn a plain git worktree into a clone. */
  adopt: { root: string; worktree: OtherWorktree } | null;
  /** Stop using clove on a repo (`clove deinit --all`). */
  removeRepo: { root: string; name: string } | null;
  /**
   * Per repo root, lineages opened or closed by hand, in the map (bulbs) and
   * the list (tree rows) alike. Not saved. Unset, a big lineage starts folded
   * and a small one open (map/lineage.ts foldable).
   */
  openBulbs: Record<string, readonly string[]>;
  closedBulbs: Record<string, readonly string[]>;
  /** Pick a checkpoint to rewind a clone to. */
  rewind: { root: string; clone: CloneInfo } | null;
  /** The processes using a clone, or every clone of the repo when `clone` is null. */
  processes: { root: string; clone: string | null } | null;
  activity: boolean;
  upgrade: boolean;
  /** Pick a group for these clones, or name a new one. */
  groupPick: { root: string; clones: string[] } | null;
  /** Rename or recolour a group. */
  groupEdit: { root: string; name: string } | null;
  /** Per repo root, the groups folded in the clone list. */
  foldedGroups: Record<string, readonly string[]>;
  /** Per repo root, the groups the list and the map show (UNGROUPED for clones in none); empty: all. */
  groupFilter: Record<string, readonly string[]>;
  /** Per repo root, the clones picked for a bulk action: the list's checkboxes and the map's marquee share them. */
  marked: Record<string, readonly string[]>;
};

const NONE: readonly string[] = [];
// Above `state`, which reads them when the module loads.
const FOLDED_KEY = "clove.foldedGroups";
const FILTER_KEY = "clove.groupFilter";

/** The clones picked in `root`, in the list or on the map. */
export function useMarked(root: string): readonly string[] {
  return useUi().marked[root] ?? NONE;
}

/** Sets the clones picked in `root`; a function gets the current ones. */
export function setMarked(root: string, next: Iterable<string> | ((now: ReadonlySet<string>) => Iterable<string>)) {
  const now = new Set(state.marked[root] ?? []);
  const value = [...new Set(typeof next === "function" ? next(now) : next)];
  if (value.length === now.size && value.every((n) => now.has(n))) return;
  setUi({ marked: { ...state.marked, [root]: value } });
}

/** Shows (or, with `open` false, folds) these clones' forks, on the map and in the list of `root`. */
export function setBulbs(root: string, names: string[], open: boolean) {
  const opened = new Set(state.openBulbs[root] ?? []);
  const closed = new Set(state.closedBulbs[root] ?? []);
  for (const n of names) {
    if (open) {
      opened.add(n);
      closed.delete(n);
    } else {
      opened.delete(n);
      closed.add(n);
    }
  }
  setUi({
    openBulbs: { ...state.openBulbs, [root]: [...opened] },
    closedBulbs: { ...state.closedBulbs, [root]: [...closed] },
  });
}

let state: UiState = {
  palette: false,
  newClone: null,
  addRepo: false,
  remove: null,
  rename: null,
  close: null,
  removeWorktree: null,
  adopt: null,
  removeRepo: null,
  openBulbs: {},
  closedBulbs: {},
  rewind: null,
  processes: null,
  activity: false,
  upgrade: false,
  groupPick: null,
  groupEdit: null,
  foldedGroups: readFolded(),
  groupFilter: readStored(FILTER_KEY),
  marked: {},
};

function readFolded(): Record<string, readonly string[]> {
  return readStored(FOLDED_KEY);
}

function readStored(key: string): Record<string, readonly string[]> {
  try {
    return JSON.parse(localStorage.getItem(key) ?? "{}");
  } catch {
    return {};
  }
}

/** Stands for "in no group" in a group filter. */
export const UNGROUPED = "~";

/** Shows only these groups' clones in `root` (empty: all); remembered on this computer. */
export function setGroupFilter(root: string, groups: readonly string[]) {
  const next = { ...state.groupFilter, [root]: [...groups] };
  if (!groups.length) delete next[root];
  try {
    localStorage.setItem(FILTER_KEY, JSON.stringify(next));
  } catch {
    // Private mode: the filter lasts until the window reloads.
  }
  setUi({ groupFilter: next });
}

/** Whether a clone passes `root`'s group filter. */
export function passesFilter(filter: readonly string[], group: string | undefined) {
  return !filter.length || filter.includes(group ?? UNGROUPED);
}

/** Folds or unfolds a group's section in the list of `root`; remembered on this computer. */
export function foldGroup(root: string, group: string, folded: boolean) {
  const now = new Set(state.foldedGroups[root] ?? []);
  if (folded) now.add(group);
  else now.delete(group);
  const next = { ...state.foldedGroups, [root]: [...now] };
  try {
    localStorage.setItem(FOLDED_KEY, JSON.stringify(next));
  } catch {
    // Private mode: folds last until the window reloads.
  }
  setUi({ foldedGroups: next });
}
const subs = new Set<() => void>();

export function setUi(p: Partial<UiState>) {
  state = { ...state, ...p };
  for (const s of subs) s();
}

export function getUi() {
  return state;
}

export function useUi(): UiState {
  return useSyncExternalStore(
    (cb) => {
      subs.add(cb);
      return () => subs.delete(cb);
    },
    () => state,
  );
}
