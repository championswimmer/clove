// The sidebar's order is clove-core's (`set_repo_order`); these keep the
// cached lists in step while it saves, and lay the rows out mid-drag.

/** `items` with the one at `from` moved to `to`. */
export function moveItem<T>(items: readonly T[], from: number, to: number): T[] {
  const out = [...items];
  if (from < 0 || from >= out.length) return out;
  const [x] = out.splice(from, 1);
  out.splice(Math.max(0, Math.min(to, out.length)), 0, x);
  return out;
}

/** `items` in the order of `roots`; ones it doesn't name after, as they came. */
export function arrange<T extends { root: string }>(items: readonly T[], roots: readonly string[]): T[] {
  const at = new Map(roots.map((r, i) => [r, i]));
  const rank = (t: T) => at.get(t.root) ?? roots.length;
  return items
    .map((t, i) => [t, i] as const)
    .sort(([a, i], [b, j]) => rank(a) - rank(b) || i - j)
    .map(([t]) => t);
}

/** Where a row dragged `dy` pixels from `from` lands, rows `pitch` apart. */
export function dropIndex(from: number, dy: number, pitch: number, count: number): number {
  return Math.max(0, Math.min(count - 1, from + Math.round(dy / pitch)));
}

/** How far row `i` slides to make room while `from` is held over `over`. */
export function shiftFor(i: number, from: number, over: number, pitch: number): number {
  if (from < over && i > from && i <= over) return -pitch;
  if (from > over && i >= over && i < from) return pitch;
  return 0;
}
