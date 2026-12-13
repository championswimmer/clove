// Golden builds another process runs, for the browser build. `?bgrefresh=1`
// starts one for the first repo, as the background service would: it sits
// on a slow warm step for a minute and a half, then swaps in a new image,
// unless cancelled. The app's own refresh ops can be cancelled here too.

import { CloveError } from "@/lib/errors";
import type { RefreshProgress, RefreshStep } from "@/lib/types";

type Build = {
  pid: number;
  command: string;
  since: number;
  /** Steps with the second (unix) each starts, and how long it runs; `unchanged` ones pass at once. */
  steps: { step: string; at: number; secs: number; unchanged?: number }[];
  endsAt: number;
  cancelling: boolean;
};

const builds = new Map<string, Build>();
/** Roots whose build was cancelled, and when: auto refresh holds off. */
const cancelledAt = new Map<string, number>();
/** Roots with an app refresh op asked to stop. */
const ownCancels = new Set<string>();
const ownRunning = new Set<string>();
/** The app's own refresh ops, as their progress record has them. */
const ownProgress = new Map<string, RefreshProgress>();

const nowSecs = () => Date.now() / 1000;

/** A plan read top to bottom: each step starts when the one before ends. */
function timeline(start: number, plan: [string, number, number?][]): Build["steps"] {
  let at = start;
  return plan.map(([step, secs, unchanged]) => {
    const s = { step, at, secs: unchanged ? 0 : secs, unchanged };
    at += s.secs;
    return s;
  });
}

export function seedBuilds(firstRoot: string | undefined) {
  if (!firstRoot || !new URLSearchParams(globalThis.location?.search).get("bgrefresh")) return;
  const t = nowSecs();
  // A dozen done or unchanged, then a slow one for a minute and a half, then the rest quickly.
  const steps = timeline(t - 74, [
    ["clone golden", 1.4],
    ["mount", 0.2],
    ["fetch", 2.3],
    ["checkout", 1.6],
    ["copy files", 0.3],
    ["warm mise", 0, 41],
    ["warm pnpm", 0, 41],
    ["warm cargo", 0, 41],
    ["warm go-mod", 3.1],
    ["warm pnpm-generate", 16.8],
    ["warm prisma", 7.4],
    ["warm generate", 131],
    ["warm docs", 2.2],
    ["warm uv", 0, 41],
    ["warm bundle", 3.6],
    ["index", 1.2],
    ["unmount", 0.6],
  ]);
  const last = steps[steps.length - 1];
  builds.set(firstRoot, {
    pid: 48213,
    command: "clove refresh --all-repos --if-stale --prs",
    since: Math.floor(t - 74),
    steps,
    endsAt: last.at + last.secs,
    cancelling: false,
  });
}

/** `?bginit=1`: `clove init` from a terminal builds `root`'s first image, a step every few seconds. */
export function seedInit(root: string) {
  const t = nowSecs();
  const steps = timeline(t - 9, [
    ["create image", 1.1],
    ["mount", 0.3],
    ["fetch", 4.2],
    ["checkout", 2.6],
    ["copy files", 0.4],
    ["warm mise", 14],
    ["warm pnpm", 48],
    ["warm prisma", 9],
    ["warm generate", 36],
    ["index", 1.4],
    ["unmount", 0.6],
  ]);
  const last = steps[steps.length - 1];
  builds.set(root, {
    pid: 51907,
    command: "clove init",
    since: Math.floor(t - 9),
    steps,
    endsAt: last.at + last.secs,
    cancelling: false,
  });
}

function stepsAt(b: Build, t: number): RefreshStep[] {
  return b.steps.map((s) => {
    const base = { name: s.step, started_at: null, ms: null, since_gen: null, detail: null };
    if (t < s.at) return { ...base, state: "pending" as const };
    if (s.unchanged) return { ...base, state: "unchanged" as const, since_gen: s.unchanged };
    const started_at = Math.floor(s.at);
    if (t < s.at + s.secs) return { ...base, state: "running" as const, started_at };
    return { ...base, state: "done" as const, started_at, ms: Math.round(s.secs * 1000) };
  });
}

/**
 * The build running for `root`, finishing it (`onDone`) once its time is up.
 */
export function buildOf(root: string, onDone: () => void): RefreshProgress | null {
  const b = builds.get(root);
  if (!b) return null;
  const t = nowSecs();
  if (t >= b.endsAt) {
    builds.delete(root);
    onDone();
    return null;
  }
  const cur = [...b.steps].reverse().find((s) => s.at <= t && !s.unchanged);
  return {
    pid: b.pid,
    command: b.command,
    since: b.since,
    step: cur?.step ?? null,
    step_since: cur ? Math.floor(cur.at) : null,
    cancelling: b.cancelling,
    steps: stepsAt(b, t),
  };
}

/** The build's log: what `clove refresh` prints, with the running step's output. */
export function buildLog(root: string, lines: number): string[] {
  const own = ownProgress.get(root);
  const b = builds.get(root);
  const out: string[] = [];
  const steps = b ? stepsAt(b, nowSecs()) : own?.steps;
  if (!steps) return [];
  out.push(`${root.split("/").pop()}: \`${b?.command ?? "Clove"}\` (pid ${b?.pid ?? 1})`);
  for (const s of steps) {
    if (s.state === "done") out.push(`  ✓ ${s.name.padEnd(24)} ${((s.ms ?? 0) / 1000).toFixed(1).padStart(5)}s`);
    if (s.state === "unchanged") out.push(`  · ${s.name.padEnd(24)} unchanged since gen ${s.since_gen}`);
    if (s.state === "running") {
      const n = Math.floor(nowSecs() - (s.started_at ?? nowSecs()));
      for (let i = 0; i <= n; i++)
        out.push(`    │ ${OUTPUT[i % OUTPUT.length].replace("#", String((Math.floor(i / OUTPUT.length) % 64) + 1))}`);
    }
  }
  return out.slice(-lines);
}

const OUTPUT = [
  "generating client for schema # of 64",
  "  ↳ wrote packages/api/src/gen/model_#.ts",
  "  ↳ wrote packages/web/src/gen/hooks_#.ts",
  "checking types (pass #)",
];

/** The app's own refresh op running for `root`, as its progress record has it. */
export function ownProgressOf(root: string): RefreshProgress | null {
  const p = ownProgress.get(root);
  return p ? { ...p, steps: p.steps?.map((s) => ({ ...s })) } : null;
}

export function cancelledSince(root: string): number | null {
  return cancelledAt.get(root) ?? null;
}

export function clearCancelled(root: string) {
  cancelledAt.delete(root);
}

/** `cancel_refresh`: stops the app's own op, or the other process's build after a beat. */
export function cancelBuild(root: string): RefreshProgress | null {
  if (ownRunning.has(root)) {
    ownCancels.add(root);
    cancelledAt.set(root, Math.floor(nowSecs()));
    return {
      pid: 1,
      command: "Clove",
      since: Math.floor(nowSecs()),
      step: null,
      step_since: null,
      cancelling: true,
    };
  }
  const b = builds.get(root);
  if (!b) return null;
  b.cancelling = true;
  setTimeout(() => {
    builds.delete(root);
    cancelledAt.set(root, Math.floor(nowSecs()));
  }, 1200);
  const p = buildOf(root, () => {});
  return p && { ...p, cancelling: true };
}

/** Brackets one of the app's own refresh ops so Cancel can reach it, and records its steps. */
export function ownBuild(root: string, plan: string[] = []) {
  ownRunning.add(root);
  ownCancels.delete(root);
  const since = Math.floor(nowSecs());
  const p: RefreshProgress = {
    pid: 1,
    command: "Clove",
    since,
    step: null,
    step_since: null,
    cancelling: false,
    steps: plan.map((name) => ({
      name,
      state: "pending",
      started_at: null,
      ms: null,
      since_gen: null,
      detail: null,
    })),
  };
  if (plan.length) ownProgress.set(root, p);
  return {
    /** Marks `step` running (`ms` null) or done after `ms`. */
    step(step: string, ms: number | null) {
      const s = p.steps?.find((x) => x.name === step);
      if (!s) return;
      if (ms == null) {
        s.state = "running";
        s.started_at = Math.floor(nowSecs());
        p.step = step;
        p.step_since = s.started_at;
      } else {
        s.state = "done";
        s.ms = ms;
      }
    },
    /** Throws the cancel refusal once Cancel was pressed. */
    check(generation: number | null) {
      if (!ownCancels.has(root)) return;
      throw new CloveError({
        kind: "cancelled",
        message:
          generation == null
            ? "cancelled: no golden image was built"
            : `refresh cancelled: the golden image stays at gen ${generation}`,
      });
    },
    done() {
      ownRunning.delete(root);
      ownCancels.delete(root);
      ownProgress.delete(root);
    },
  };
}
