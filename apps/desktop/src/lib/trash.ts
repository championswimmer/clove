import type { Removed, TrashRow } from "./types";

/** How a removal is named on screen, from who asked for it. */
export const REMOVED_BY: Record<Removed["by"], string> = {
  hand: "Removed",
  prune: "Pruned",
  "auto-prune": "Auto-pruned",
  "claude-hook": "Removed by Claude Code",
  "opencode-hook": "Removed by OpenCode",
};

/** "deleted in 3d": when `clove gc` or the service deletes an entry for good. */
export function expiresIn(expiresAt: number, now: number): string {
  const left = expiresAt - now;
  if (left <= 0) return "deleted at the next cleanup";
  if (left < 3600) return `deleted in ${Math.max(1, Math.round(left / 60))}m`;
  if (left < 86_400) return `deleted in ${Math.round(left / 3600)}h`;
  return `deleted in ${Math.round(left / 86_400)}d`;
}

/** "7 days", "12 hours": how long `trash.keep` keeps a removed clone. */
export function keepFor(secs: number): string {
  const unit = (n: number, w: string) => `${n} ${w}${n === 1 ? "" : "s"}`;
  if (secs >= 86_400) return unit(Math.round(secs / 86_400), "day");
  if (secs >= 3600) return unit(Math.round(secs / 3600), "hour");
  return unit(Math.max(1, Math.round(secs / 60)), "minute");
}

/** The remove dialog's force switch: what it does to uncommitted changes, which the trash keeps unless it is off. */
export function forceText(many: boolean, keepSecs: number): string {
  if (keepSecs > 0)
    return `Remove anyway: the changes go to the trash with ${many ? "them" : "it"}, restorable for ${keepFor(keepSecs)}`;
  return "Delete the changes and remove anyway";
}

export const totalBytes = (rows: TrashRow[]) => rows.reduce((n, r) => n + r.bytes, 0);

/** Newest first, as `clove trash` lists them. */
export const sortTrash = (rows: TrashRow[]) => [...rows].sort((a, b) => b.at - a.at);

/** Rows per repo, repos in the order their newest entry came. */
export function byRepo(rows: TrashRow[]): { repo: string; root: string; rows: TrashRow[] }[] {
  const out: { repo: string; root: string; rows: TrashRow[] }[] = [];
  for (const r of sortTrash(rows)) {
    const g = out.find((x) => x.root === r.root);
    if (g) g.rows.push(r);
    else out.push({ repo: r.repo, root: r.root, rows: [r] });
  }
  return out;
}

/** The name offered when a restore finds its name taken: `<name>-restored`, then `-2`, ... */
export function restoreAsName(name: string, taken: string[]): string {
  const base = `${name}-restored`;
  if (!taken.includes(base)) return base;
  for (let n = 2; ; n++) if (!taken.includes(`${base}-${n}`)) return `${base}-${n}`;
}

/** The refusal core gives when the name is taken now; it offers `--as`. */
export const isNameClash = (message: string) => message.includes("--as <new-name>");

/**
 * The trash entries a batch removal just made in `root`, for its Undo: the
 * newest entry of each removed name, removed at or after `since`.
 */
export function justTrashed(rows: TrashRow[], root: string, names: string[], since: number): TrashRow[] {
  return names.flatMap((n) => {
    const hit = sortTrash(rows).find((r) => r.root === root && r.name === n && r.at >= since);
    return hit ? [hit] : [];
  });
}
