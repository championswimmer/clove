// Clone groups: the palette they share with machines, and how the list and
// the map order and split clones by group.

import type { CloneInfo, GroupSuggestion } from "./types";

/** Tile colours, from the app's palette: mid-tones that read in both themes. Machines and groups use it. */
export const PALETTE: Record<string, string> = {
  bottle: "#3f8f63",
  sage: "#7a9a6a",
  teal: "#2f8a87",
  blue: "#4f7fb8",
  plum: "#8a5a96",
  red: "#c0564a",
  amber: "#c08a2c",
  slate: "#6b7480",
};

export const groupHex = (color: string | undefined) => PALETTE[color ?? ""] ?? PALETTE.bottle;

/** A group's section: its name (null for the ungrouped) and its clones, in the order given. */
export type Section<T> = { group: string | null; items: T[] };

/**
 * Splits rows into a section per group, groups by name and the ungrouped
 * last; each keeps its rows' order. `groupOf` says a row's group (a fork's
 * is its top clone's, so lineages never split).
 */
export function sections<T>(rows: T[], groupOf: (r: T) => string | null | undefined): Section<T>[] {
  const by = new Map<string | null, T[]>();
  for (const r of rows) {
    const g = groupOf(r) ?? null;
    const list = by.get(g);
    if (list) list.push(r);
    else by.set(g, [r]);
  }
  const named = [...by.keys()].filter((g): g is string => g !== null).sort((a, b) => a.localeCompare(b));
  const out = named.map((g) => ({ group: g as string | null, items: by.get(g) ?? [] }));
  const rest = by.get(null);
  if (rest) out.push({ group: null, items: rest });
  return out;
}

/** The suggestion naming this clone, if any. */
export function suggestionFor(name: string, suggestions: GroupSuggestion[] | undefined) {
  return suggestions?.find((s) => s.clones.includes(name));
}

/** Its group, unless the given clones disagree. */
export function sharedGroup(clones: CloneInfo[]): string | null {
  const first = clones[0]?.group ?? null;
  return clones.every((c) => (c.group ?? null) === first) ? first : null;
}
