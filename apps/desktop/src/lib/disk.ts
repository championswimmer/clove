// Shapes and colors for the disk usage views (`clove du`).
import type { RepoUsage, UsageItem, UsageKind } from "./types";

export type Rect = { x: number; y: number; w: number; h: number };

/**
 * Squarified treemap (Bruls, Huizing, van Wijk): `values` laid out in `box`,
 * largest first, keeping each rectangle as square as it can. Returns one
 * rectangle per value, in the input order.
 */
export function squarify(values: number[], box: Rect): Rect[] {
  const total = values.reduce((a, v) => a + Math.max(0, v), 0);
  const out: Rect[] = values.map(() => ({ x: box.x, y: box.y, w: 0, h: 0 }));
  if (total <= 0 || box.w <= 0 || box.h <= 0) return out;
  const scale = (box.w * box.h) / total;
  const order = values
    .map((v, i) => ({ i, a: Math.max(0, v) * scale }))
    .filter((it) => it.a > 0)
    .sort((p, q) => q.a - p.a);
  let rect = { ...box };
  let row: typeof order = [];
  const worst = (r: typeof order, side: number) => {
    const s = r.reduce((n, it) => n + it.a, 0);
    const max = Math.max(...r.map((it) => it.a));
    const min = Math.min(...r.map((it) => it.a));
    return Math.max((side * side * max) / (s * s), (s * s) / (side * side * min));
  };
  const place = (r: typeof order) => {
    const s = r.reduce((n, it) => n + it.a, 0);
    if (rect.w >= rect.h) {
      const w = s / rect.h;
      let y = rect.y;
      for (const it of r) {
        const h = it.a / w;
        out[it.i] = { x: rect.x, y, w, h };
        y += h;
      }
      rect = { x: rect.x + w, y: rect.y, w: rect.w - w, h: rect.h };
    } else {
      const h = s / rect.w;
      let x = rect.x;
      for (const it of r) {
        const w = it.a / h;
        out[it.i] = { x, y: rect.y, w, h };
        x += w;
      }
      rect = { x: rect.x, y: rect.y + h, w: rect.w, h: rect.h - h };
    }
  };
  for (const it of order) {
    const side = Math.min(rect.w, rect.h);
    if (!row.length || worst([...row, it], side) <= worst(row, side)) row.push(it);
    else {
      place(row);
      row = [it];
    }
  }
  if (row.length) place(row);
  return out;
}

/** Hues for clones, in turn: teal, blue, violet, pink, coral, orange, mint. */
const CLONE_HUES = [195, 250, 292, 345, 22, 55, 160];

/** A fill from the shared lightness and chroma, so light and dark both read (styles.css `--du-*`). */
export const fill = (hue: number, chroma = 1) => `oklch(var(--du-l) calc(var(--du-c) * ${chroma}) ${hue})`;

/** Colors of a repo's items: clones take the hues in turn, everything else one color per kind. */
export function itemColors(items: UsageItem[]): string[] {
  let n = 0;
  return items.map((i) => {
    if (i.kind === "clone") return fill(CLONE_HUES[n++ % CLONE_HUES.length]);
    return KIND_COLOR[i.kind];
  });
}

const KIND_COLOR: Record<UsageKind, string> = {
  golden: fill(88, 1.1),
  clone: fill(195),
  spare: fill(150, 0.55),
  trash: fill(18, 0.35),
  shared: fill(80, 0.4),
  old_golden: fill(88, 0.45),
  leftover: fill(60, 0.7),
  slack: fill(160, 0.08),
  state: fill(160, 0.12),
  logs: fill(160, 0.08),
};

export const KIND_LABEL: Record<UsageKind, string> = {
  golden: "golden image",
  clone: "clone",
  spare: "spare clone",
  trash: "in the trash",
  shared: "shared",
  old_golden: "older golden image",
  leftover: "leftover",
  slack: "free in the pool",
  state: "state",
  logs: "logs",
};

/** What an item's name says to a person. */
export function itemTitle(i: UsageItem): string {
  if (i.kind === "golden") return "Golden image";
  if (i.kind === "spare") return "Spare clone";
  if (i.kind === "shared") return "Shared by clones";
  if (i.kind === "state") return "Records and git state";
  if (i.kind === "logs") return "Logs";
  if (i.kind === "slack") return "Free space in the pool";
  if (i.kind === "old_golden") return i.name.replace(/^golden image/, "Older golden image");
  return i.name;
}

/** Which items `clove du --inside` can look into, and under what name. */
export function insideName(i: UsageItem): string | null {
  if (i.kind === "golden") return "golden";
  if (i.kind === "clone" && i.path) return i.name;
  return null;
}

/** Colors for `Inside.kinds`, by folder kind. */
export function insideKindColor(name: string): string {
  const hue: Record<string, number> = {
    node_modules: 55,
    target: 22,
    "build output": 292,
    ".git": 250,
    venv: 160,
    ".venv": 160,
  };
  return name in hue ? fill(hue[name]) : fill(160, 0.12);
}

/** A repo's total split in four, for the bars of the all-repos view. */
export type RepoSplit = { golden: number; clones: number; trash: number; other: number };

export function splitRepo(u: RepoUsage): RepoSplit {
  const s: RepoSplit = { golden: 0, clones: 0, trash: 0, other: 0 };
  for (const i of u.items) {
    if (i.kind === "golden") s.golden += i.bytes;
    else if (i.kind === "clone" || i.kind === "spare") s.clones += i.bytes;
    else if (i.kind === "trash") s.trash += i.bytes;
    else s.other += i.bytes;
  }
  // With an unknown split the items say nothing: it all goes in one bar.
  if (u.split === "unknown") return { golden: 0, clones: 0, trash: 0, other: u.total_bytes };
  return s;
}

export const SPLIT_COLOR: Record<keyof RepoSplit, string> = {
  golden: KIND_COLOR.golden,
  clones: fill(195),
  trash: KIND_COLOR.trash,
  other: KIND_COLOR.state,
};

/** "78 GB" of `naive` that sharing saves, never below zero. */
export const sharedOnce = (u: { total_bytes: number; naive_bytes: number }) =>
  Math.max(0, u.naive_bytes - u.total_bytes);

const pt = (cx: number, cy: number, r: number, a: number) =>
  `${(cx + r * Math.sin(a)).toFixed(2)} ${(cy - r * Math.cos(a)).toFixed(2)}`;

/**
 * SVG path of a ring sector between radii `r0` and `r1`, angles `a0` to `a1`
 * (radians, clockwise from 12 o'clock). A full turn is two half arcs, since
 * one arc can't start and end on the same point.
 */
export function annulus(cx: number, cy: number, r0: number, r1: number, a0: number, a1: number): string {
  const span = a1 - a0;
  if (span >= Math.PI * 2 - 1e-6) {
    const ring = (r: number) =>
      `M ${pt(cx, cy, r, 0)} A ${r} ${r} 0 1 1 ${pt(cx, cy, r, Math.PI)} A ${r} ${r} 0 1 1 ${pt(cx, cy, r, 0)} Z`;
    return r0 > 0 ? `${ring(r1)} ${ring(r0)}` : ring(r1);
  }
  const large = span > Math.PI ? 1 : 0;
  const outer = `M ${pt(cx, cy, r1, a0)} A ${r1} ${r1} 0 ${large} 1 ${pt(cx, cy, r1, a1)}`;
  if (r0 <= 0) return `${outer} L ${cx} ${cy} Z`;
  return `${outer} L ${pt(cx, cy, r0, a1)} A ${r0} ${r0} 0 ${large} 0 ${pt(cx, cy, r0, a0)} Z`;
}

/** An item's key across the chart, the table and the open drill-down. */
export const usageKey = (i: UsageItem) => `${i.kind}:${i.id ?? i.name}`;
