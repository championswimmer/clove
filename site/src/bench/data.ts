// The suite's data (bench-suite.json, built by `scripts/bench/run site`), read
// into what the page draws: per OS, per repo, one cell per contender.
import raw from "../data/bench-suite.json";

export type Stat = {
  median: number;
  p25: number;
  p75: number;
  min: number;
  max: number;
  n: number;
};

export type Result = {
  repo: string;
  machine: string;
  os: string;
  tool: string;
  supported: boolean;
  reason: string | null;
  complete: boolean;
  runs: number;
  failed: number;
  ready_s: Stat | null;
  disk_bytes: Stat | null;
  du_bytes: Stat | null;
  status_s: Stat | null;
  raw: { ready_s: number | null; disk_bytes: number | null; ok: boolean; error: string | null }[];
};

export type Tool = {
  id: string;
  label: string;
  url: string;
  versions: Record<string, string>;
  config: string;
};

export type Machine = {
  id: string;
  os: string;
  target: string;
  arch: string;
  host: string | null;
  model: string | null;
  runner: string | null;
  cpu: string | null;
  cpus: number | null;
  mem_gb: number | null;
  os_version: string | null;
  fs: string | null;
};

export type Repo = {
  id: string;
  url: string;
  commit: string;
  why: string;
  toolchains: string[];
  tracked_files: number;
  steps: string[];
  detected: string[];
  dropped: Record<string, string>;
  added: string[];
  after_new: string[];
  check: string;
};

export type OneTime = {
  repo: string;
  machine: string;
  clove_init_s: number | null;
  clove_init_disk_bytes: number | null;
  rift_init_s: number | null;
  main_setup_s: number | null;
  fetch_s: number | null;
  clove_version: string | null;
  clove_commit: string | null;
  plan: { runs: number; warmup: number; order: string; runs_reason?: string } | null;
};

type Suite = {
  generated_at: string;
  tools: Tool[];
  machines: Machine[];
  repos: Repo[];
  results: Result[];
  one_time: OneTime[];
};

export const suite = raw as unknown as Suite;

export type Os = "macos" | "linux";
export const OSES: Os[] = ["macos", "linux"];
export const OS_LABEL: Record<Os, string> = { macos: "macOS", linux: "Linux" };

/** The machines the headline numbers come from, in order of preference. The
 * GitHub runners are a cross-check, shown on their own. */
export const PRIMARY: Record<Os, string[]> = {
  macos: ["macos-tart"],
  linux: ["linux-orbstack", "linux-tart"],
};
export const CROSS_CHECK = suite.machines.filter((m) => m.target === "ci").map((m) => m.id);

/** Draw order and identity. clove first; git worktree is the baseline. */
export const TOOL_ORDER = [
  "clove",
  "clove-spare",
  "git-worktree",
  "worktrunk",
  "gtr",
  "wtp",
  "rift",
];
export const OTHERS = ["git-worktree", "worktrunk", "gtr", "wtp", "rift"];

export type Shape = "circle" | "ring" | "square" | "triangle" | "diamond" | "down" | "cross";

/** Colours checked with the dataviz validator against --paper. blue/violet and
 * green/grey are close for some colour-blind readers, so every tool also has
 * its own shape. */
export const STYLE: Record<string, { color: string; shape: Shape; short: string }> = {
  clove: { color: "var(--bottle)", shape: "circle", short: "clove" },
  "clove-spare": { color: "var(--bottle)", shape: "ring", short: "clove, spare" },
  "git-worktree": { color: "#a7aea8", shape: "square", short: "git worktree" },
  worktrunk: { color: "#3987e5", shape: "triangle", short: "worktrunk" },
  gtr: { color: "#d55181", shape: "diamond", short: "gtr" },
  wtp: { color: "#c98500", shape: "down", short: "wtp" },
  rift: { color: "#9085e9", shape: "cross", short: "rift" },
};

export const toolById = new Map(suite.tools.map((t) => [t.id, t]));
export const machineById = new Map(suite.machines.map((m) => [m.id, m]));
export const tools = TOOL_ORDER.map((id) => toolById.get(id)).filter((t): t is Tool => !!t);

export type Cell =
  | { kind: "ok"; r: Result; partial: boolean }
  | { kind: "failed"; r: Result; error: string | null }
  | { kind: "unsupported"; reason: string }
  | { kind: "pending" };

function cellOf(r: Result | undefined): Cell {
  if (!r) return { kind: "pending" };
  if (!r.supported) return { kind: "unsupported", reason: r.reason ?? "doesn't run here" };
  if (r.ready_s && r.ready_s.n > 0) return { kind: "ok", r, partial: !r.complete };
  if (r.runs > 0 && r.failed >= r.runs) {
    const error = r.raw.find((x) => !x.ok)?.error ?? null;
    return { kind: "failed", r, error };
  }
  return { kind: "pending" };
}

export type RepoRun = {
  repo: Repo;
  machine: Machine | null;
  cells: Record<string, Cell>;
  oneTime: OneTime | null;
};

/** One repo on one machine. */
export function runOn(repo: Repo, machineId: string | null): RepoRun {
  const rows = machineId
    ? suite.results.filter((r) => r.repo === repo.id && r.machine === machineId)
    : [];
  const cells: Record<string, Cell> = {};
  for (const id of TOOL_ORDER) cells[id] = cellOf(rows.find((r) => r.tool === id));
  return {
    repo,
    machine: machineId ? (machineById.get(machineId) ?? null) : null,
    cells,
    oneTime: suite.one_time.find((o) => o.repo === repo.id && o.machine === machineId) ?? null,
  };
}

/** One repo on an OS: the first primary machine that has run anything of it. */
export function runFor(repo: Repo, os: Os): RepoRun {
  const machine = PRIMARY[os].find((m) =>
    suite.results.some(
      (r) => r.repo === repo.id && r.machine === m && (r.runs > 0 || !r.supported),
    ),
  );
  return runOn(repo, machine ?? null);
}

export const byOs: Record<Os, RepoRun[]> = {
  macos: suite.repos.map((r) => runFor(r, "macos")),
  linux: suite.repos.map((r) => runFor(r, "linux")),
};

/** Median time or disk when the cell has finished all its runs. */
export function done(c: Cell, key: "ready_s" | "disk_bytes" = "ready_s"): number | null {
  return c.kind === "ok" && !c.partial ? (c.r[key]?.median ?? null) : null;
}

export function median(xs: number[]): number {
  const s = [...xs].sort((a, b) => a - b);
  const m = Math.floor(s.length / 2);
  return s.length % 2 ? s[m] : (s[m - 1] + s[m]) / 2;
}

/** The fastest finished contender other than clove, for one repo. */
export function fastestOther(run: RepoRun, key: "ready_s" | "disk_bytes" = "ready_s") {
  let best: { id: string; v: number } | null = null;
  for (const id of OTHERS) {
    const v = done(run.cells[id], key);
    if (v !== null && (!best || v < best.v)) best = { id, v };
  }
  return best;
}

/** Within 5% of each other, two medians are a tie: run-to-run noise is that big. */
export type Verdict = "faster" | "even" | "slower";
export function verdict(clove: number, other: number): Verdict {
  if (clove < other * 0.95) return "faster";
  if (other < clove * 0.95) return "slower";
  return "even";
}

export type Summary = {
  repos: number;
  total: number;
  vsWorktree: number | null;
  vsWorktreeSpare: number | null;
  vsBest: number | null;
  diskClove: number | null;
  diskWorktree: number | null;
  diskRepos: number;
  diskSmall: number;
  cloveFastest: number;
  even: string[];
  slower: string[];
  compared: number;
};

/** The hero numbers for one OS, over the repos where both sides finished. */
export function summarize(os: Os): Summary {
  const runs = byOs[os];
  const vsWorktree: number[] = [];
  const vsWorktreeSpare: number[] = [];
  const vsBest: number[] = [];
  const diskClove: number[] = [];
  const diskWorktree: number[] = [];
  const even: string[] = [];
  const slower: string[] = [];
  let cloveFastest = 0;
  let compared = 0;
  for (const run of runs) {
    const clove = done(run.cells.clove);
    if (clove === null) continue;
    const git = done(run.cells["git-worktree"]);
    if (git !== null) vsWorktree.push(git / clove);
    const spare = done(run.cells["clove-spare"]);
    if (git !== null && spare !== null) vsWorktreeSpare.push(git / spare);
    const best = fastestOther(run);
    if (best) {
      vsBest.push(best.v / clove);
      compared++;
      const v = verdict(clove, best.v);
      if (v === "faster") cloveFastest++;
      else (v === "even" ? even : slower).push(run.repo.id);
    }
    const gd = done(run.cells["git-worktree"], "disk_bytes");
    const cd = done(run.cells.clove, "disk_bytes");
    if (gd !== null && cd !== null) {
      diskWorktree.push(gd);
      diskClove.push(Math.max(cd, 0));
    }
  }
  return {
    repos: vsWorktree.length,
    total: runs.length,
    vsWorktree: vsWorktree.length ? median(vsWorktree) : null,
    vsWorktreeSpare: vsWorktreeSpare.length ? median(vsWorktreeSpare) : null,
    vsBest: vsBest.length ? median(vsBest) : null,
    diskClove: diskClove.length ? median(diskClove) : null,
    diskWorktree: diskWorktree.length ? median(diskWorktree) : null,
    diskRepos: diskClove.length,
    diskSmall: diskClove.filter((b) => b < 20 * 2 ** 20).length,
    cloveFastest,
    even,
    slower,
    compared,
  };
}

/** The OS shown first: the one with more finished repos, macOS on a tie. */
export function defaultOs(): Os {
  const n = (os: Os) => byOs[os].filter((r) => done(r.cells.clove) !== null).length;
  return n("linux") > n("macos") ? "linux" : "macos";
}

/* ---------------------------------------------------------------- formats */

export function seconds(s: number): string {
  if (s < 1) return `${Math.max(1, Math.round(s * 1000))} ms`;
  if (s < 10) return `${s.toFixed(1)} s`;
  if (s < 120) return `${Math.round(s)} s`;
  if (s < 3600) return `${(s / 60).toFixed(s < 600 ? 1 : 0)} min`;
  return `${(s / 3600).toFixed(1)} h`;
}

export function bytes(b: number): string {
  const n = Math.max(b, 0);
  if (n < 2 ** 20) return "<1 MB";
  for (const [unit, size] of [
    ["GB", 2 ** 30],
    ["MB", 2 ** 20],
  ] as const) {
    if (n >= size) return `${(n / size).toFixed(n < 10 * size && unit === "GB" ? 1 : 0)} ${unit}`;
  }
  return `${n} B`;
}

export function times(x: number): string {
  if (x >= 100) return `${Math.round(x / 10) * 10}×`;
  if (x >= 10) return `${Math.round(x)}×`;
  return `${x.toFixed(1)}×`;
}

/** "Ubuntu 24.04 in OrbStack, 15 CPUs, 8 GB, btrfs". */
export function machineLine(m: Machine): string {
  const where =
    m.target === "orb"
      ? "in OrbStack"
      : m.target === "tart"
        ? "in a tart VM"
        : m.target === "ci"
          ? `on GitHub's ${m.runner} runner`
          : "";
  const os = (m.os_version ?? m.os)
    .replace(/, kernel.*$/, "")
    .replace(/ LTS$/, "")
    .replace(/\.\d+$/, "");
  const parts = [`${os} ${where}`.trim()];
  if (m.cpus) parts.push(`${m.cpus} CPUs`);
  if (m.mem_gb) parts.push(`${m.mem_gb} GB`);
  if (m.fs) parts.push(m.fs);
  return parts.join(", ");
}

export function hostOf(machines: Machine[]): string | null {
  const host = machines.find((m) => m.host)?.host;
  return host ? host.replace(/^Mac[\d,]+, /, "") : null;
}

export function cloveVersion(): string {
  const v = new Set(
    suite.one_time.map((o) => o.clove_version?.replace(/^clove /, "")).filter(Boolean),
  );
  return [...v].join(", ");
}

/** The version of a tool on the machines the page charts. */
export function versionOf(tool: Tool): string {
  const machines = [...PRIMARY.macos, ...PRIMARY.linux];
  const v = new Set(
    machines
      .map((m) => tool.versions[m])
      .filter(Boolean)
      .map((s) => /^[a-z ]*v?(\d+\.\d+(\.\d+)?)\b/.exec(s)?.[1])
      .filter((s): s is string => !!s),
  );
  return [...v].join(", ");
}
