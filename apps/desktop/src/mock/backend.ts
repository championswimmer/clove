// In-browser stand-in for the Tauri commands, with simulated operations that
// stream the same events the Rust side emits. Used by `pnpm dev` in a browser,
// the screenshot script, and later the landing page.

import type { Command, CommandHandlers } from "@/lib/commands";
import { needsForce, risks } from "@/lib/deinit";
import { CloveError, toCmdError } from "@/lib/errors";
import { repoName } from "@/lib/ops";
import { prSpec } from "@/lib/pr-spec";
import { WAIT_STEP } from "@/lib/refresh";
import { arrange } from "@/lib/repo-order";
import type {
  AgentsSetResult,
  AppId,
  BusyClone,
  Check,
  CheckProgress,
  Checkpoint,
  Cleanup,
  CloneInfo,
  CloneProcess,
  Closed,
  CloveEvent,
  DeinitPlan,
  Discovered,
  FieldKind,
  FieldState,
  FstabOutcome,
  FstabPlan,
  GoldenStatus,
  InitPreview,
  Layer,
  LiveInDrift,
  Machine,
  NestedNote,
  OpRequest,
  Refs,
  Renamed,
  RenderInfo,
  RepoCandidate,
  RepoConfig,
  RepoRef,
  RepoStatus,
  RepoSummary,
  ShellStatus,
  TrashItem,
  TrashRow,
  UpgradeState,
} from "@/lib/types";
import { mockBranchChecks, mockRemoveBranches, mockRemovedBranches } from "./branches";
import {
  buildLog,
  buildOf,
  cancelBuild,
  cancelledSince,
  clearCancelled,
  ownBuild,
  ownProgressOf,
  seedBuilds,
  seedInit,
} from "./builds";
import { MOCK_ATTRS, MOCK_PACKAGES, MOCK_PATCH } from "./diff";
import { mockDiskUsage, mockInside } from "./disk";
import {
  BG_INIT_ROOT,
  CARGO_OUTPUT,
  type MockRepo,
  machineChecks,
  PNPM_OUTPUT,
  seed,
  seedCheckpoints,
  worktreeCheck,
} from "./fixtures";
import { mockGroupCommands } from "./groups";
import { mockSchedule } from "./schedule";
import { mockConversation, mockPaths, mockSessions, mockSources, mockUnwatch, mockWatch } from "./sessions";
import { mockStats } from "./stats";
import { mockSuggestions } from "./suggestions";

/** A `?name=value` from the page URL, to play an edge case. */
const param = (name: string) => new URLSearchParams(globalThis.location?.search).get(name);

const repos = seed();
// `?many=200`: the first repo gets that many more clones, to try long lists.
const MANY = Number(param("many")) || 0;
if (MANY) {
  const r = [...repos.values()][0];
  const tops = r.clones.filter((c) => !c.forked_from);
  for (let i = 0; i < MANY; i++) {
    const c = tops[i % tops.length];
    r.clones.push({ ...c, name: `${c.name}-${i + 1}`, branch: c.branch && `${c.branch}-${i + 1}` });
  }
}
seedBuilds([...repos.keys()][0]);
if (repos.has(BG_INIT_ROOT)) seedInit(BG_INIT_ROOT);
/** Roots in the order `set_repo_order` saved; others follow by name. */
let repoOrder: string[] = [];
/** Repo groups as `set_repo_layout` saved them, in order. */
let repoGroups: { name: string; repos: string[] }[] = [];
const groupOf = (root: string) => repoGroups.find((g) => g.repos.includes(root))?.name ?? null;
/** The repo list as clove-core lays it out: by order, ungrouped first, then each group. */
function laidOut<T extends { root: string }>(items: T[]): (T & { group: string | null })[] {
  const rank = (root: string) => repoGroups.findIndex((g) => g.repos.includes(root)) + 1;
  return arrange(items, repoOrder)
    .map((t, i) => [t, i] as const)
    .sort(([a, i], [b, j]) => rank(a.root) - rank(b.root) || i - j)
    .map(([t]) => ({ ...t, group: groupOf(t.root) }));
}
const checkpoints = seedCheckpoints();
const cpKey = (root: string, name: string) => `${root}\0${name}`;
function cpsOf(root: string, name: string): Checkpoint[] {
  const k = cpKey(root, name);
  let list = checkpoints.get(k);
  if (!list) {
    list = [];
    checkpoints.set(k, list);
  }
  return list;
}
function cloneOf(root: string, name: string): CloneInfo {
  const c = get(root).clones.find((x) => x.name === name);
  if (!c) throw new Error(`no clone named \`${name}\``);
  return c;
}
function syncCount(root: string, name: string) {
  const c = get(root).clones.find((x) => x.name === name);
  if (c) c.checkpoints = cpsOf(root, name).length;
}
/** Freezes a mock clone: like clove, ids default to cp-N. */
function mockCheckpoint(root: string, name: string, label: string | null, auto = false): Checkpoint {
  const c = cloneOf(root, name);
  const list = cpsOf(root, name);
  const id = label ?? `cp-${Math.max(0, ...list.map((x) => Number(x.id.match(/^cp-(\d+)$/)?.[1] ?? 0))) + 1}`;
  if (!auto && list.some((x) => x.id === id)) throw new Error(`\`${name}\` already has a checkpoint \`${id}\``);
  const cp: Checkpoint = {
    id,
    clone: name,
    created_at: now(),
    created_ms: Date.now() % 1000,
    head: c.head,
    branch: c.branch,
    auto,
    took_ms: 30 + Math.random() * 40,
    own_bytes: 0,
  };
  const rest = list.filter((x) => x.id !== id);
  checkpoints.set(cpKey(root, name), [...rest, cp]);
  syncCount(root, name);
  return cp;
}
const MONOREPO_NOTES: NestedNote[] = [
  {
    warn: true,
    what: "go: 27 nested projects, more than nested_installs (25), so none get installed",
    dirs: Array.from({ length: 27 }, (_, i) => `services/svc-${String(i).padStart(2, "0")}`),
  },
  {
    warn: true,
    what: "pnpm can't read their lockfile, so they get no install",
    dirs: ["scripts/legacy-migration (lockfile v6, pnpm 10 reads v9)"],
  },
  {
    warn: false,
    what: "members of a parent workspace, installed with it",
    dirs: ["packages/embed/core (root workspace)"],
  },
];

/** Processes "holding" a mock clone, so a plain rewind is refused. */
const MOCK_BUSY: Record<string, string> = {
  "feat-onboarding-checklist": "zsh (pid 48213), node (pid 48390)",
};
/** Merged clones a terminal holds: cleanup keeps them until forced. */
const MOCK_HELD: Record<string, BusyClone> = {
  "docs-api-guide": {
    clone: "docs-api-guide",
    holders: [{ pid: 51207, command: "zsh", app: "Ghostty", cwd: "packages/api", idle_shell: true }],
    reason: "a Ghostty terminal is open in it (zsh, pid 51207, in packages/api)",
    pending: true,
  },
};
const heldIn = (r: MockRepo) => Object.values(MOCK_HELD).filter((b) => r.clones.some((c) => c.name === b.clone));
const mockProc = (
  pid: number,
  label: string,
  app: string | null,
  via: string | null,
  args: string,
  ports: number[] = [],
  age = 1800,
  keep: string | null = null,
): CloneProcess => ({
  pid,
  ppid: 1,
  command: label.split(" ")[0],
  label,
  args,
  app,
  via,
  ports,
  age_secs: age,
  keep,
  helper: args.includes("fsmonitor--daemon"),
});
/** Who uses each mock clone (by `root\0name`), for the process lists. */
const procs = new Map<string, CloneProcess[]>([
  [
    "/Users/ada/src/mono\0feat-onboarding-checklist",
    [
      mockProc(48213, "zsh", "Ghostty", "claude", "zsh", [], 50 * 60),
      mockProc(
        48390,
        "node",
        "Ghostty",
        "claude",
        "node ~/src/mono.clove/feat-onboarding-checklist/mono/node_modules/.bin/vite dev",
        [5173],
        42 * 60,
      ),
    ],
  ],
  [
    "/Users/ada/src/mono\0fix-cache-stampede",
    [mockProc(61022, "git fsmonitor", null, null, "git fsmonitor--daemon run --detach --ipc-threads=8", [], 38 * 60)],
  ],
  ["/Users/ada/src/mono\0review-pr-1432", [mockProc(39117, "zsh", "tmux", null, "zsh -l", [], 21 * 60)]],
  [
    "/Users/ada/src/mono\0feat-billing-v2",
    [
      mockProc(
        52844,
        "Code Helper (Plugin)",
        "Visual Studio Code",
        null,
        "Code Helper (Plugin) --type=utility",
        [],
        2 * 3600,
      ),
      mockProc(52990, "cargo", "Visual Studio Code", null, "cargo watch -x run", [8080], 3600),
      mockProc(50101, "clove", "Terminal", null, "clove", [], 2 * 3600, "clove itself"),
    ],
  ],
]);

let serviceOn = true;
let agentsState: "installed" | "outdated" | "missing" | "symlink" = "missing";
let shellOn = false;
const shellStatus = (): ShellStatus => ({
  shell: "zsh",
  installed: shellOn,
  rc: "/Users/ada/.zshrc",
  line: 'eval "$(clove shell-init zsh)"',
});
let machines: Machine[] = [{ name: "homelab", ssh: "lab.local", icon: "home", color: "teal" }];

// A Homebrew install one release behind. `start_upgrade` "relaunches" (a
// reload) on the new version, remembered for the browser tab's session.
const MOCK_LATEST = "0.2.0";
const MOCK_CURRENT = "0.1.34";
const mockUpgraded = (() => {
  try {
    return sessionStorage.getItem("clove-mock-upgraded") === "1";
  } catch {
    return false;
  }
})();
/** What the title bar shows in the browser build, where Tauri has no app version. */
export const mockAppVersion = () => (mockUpgraded ? MOCK_LATEST : MOCK_CURRENT);
function mockUpgrade(): UpgradeState {
  const current = mockAppVersion();
  return {
    current,
    latest: {
      version: MOCK_LATEST,
      url: `https://github.com/pierre-borckmans/clove/releases/tag/v${MOCK_LATEST}`,
      notes: `## What's Changed\n* feat: updates in the CLI, TUI and app by @ada in #15\n* perf: clove new in ~1 s on a fresh golden image by @ada in #13\n\n**Full Changelog**: v${MOCK_CURRENT}...v${MOCK_LATEST}`,
      published_at: "2026-11-27T13:57:33Z",
    },
    available: current !== MOCK_LATEST,
    checked_at: now(),
    error: null,
    upgrade_error: null,
    cli: "brew",
    cli_path: "/opt/homebrew/bin/clove",
    cli_version: current,
    app_source: "brew",
    restart_to: null,
  };
}
const LAYERS = [
  { label: "all repos", path: () => "/Users/ada/.config/clove/config.toml" },
  { label: "team", path: (r: MockRepo) => `${r.status.root}/.clove.toml` },
  { label: "you, this repo", path: (r: MockRepo) => `/Users/ada/.config/clove/repos/${r.status.name}.toml` },
];
// Mirrors clove_core::config::FIELDS for the browser mock.
const FIELDS: [string, string, string, FieldKind, string | null, string][] = [
  ["base", "base", "clones", { type: "text" }, null, "ref new clones branch from, e.g. origin/main"],
  ["clone_root", "live in", "clones", { type: "text" }, null, "where clones mount; {repo}, {repo_parent} and ~ expand"],
  ["image_size", "image size", "clones", { type: "size" }, "300G", "maximum size of each image"],
  ["fetch", "fetch", "clones", { type: "bool" }, "true", "fetch the base ref before creating a clone"],
  ["fetch_interval", "fetch at most", "clones", { type: "seconds" }, "5m", "skip that fetch when recent, e.g. 5m"],
  ["spare", "spare clone", "clones", { type: "bool" }, "true", "keep one clone mounted ahead of time (macOS)"],
  [
    "exec",
    "environment",
    "clones",
    { type: "choice", options: ["auto", "direnv", "mise", "none"] },
    "auto",
    "wrap step commands in direnv or mise",
  ],
  ["env", "env", "clones", { type: "map" }, "", "extra environment: NAME=value, ..."],
  ["copy", "local files", "clones", { type: "list" }, "detected", "files copied into clones; comma separated"],
  ["detect", "detect steps", "steps", { type: "bool" }, "true", "detect steps when none are configured"],
  ["refresh.auto", "auto refresh", "freshness", { type: "bool" }, "true", "refresh when a new clone finds it stale"],
  ["refresh.max_age", "max age", "freshness", { type: "duration" }, "24h", "stale after this long, e.g. 12h, 2d"],
  ["refresh.max_behind", "max behind", "freshness", { type: "int" }, "100", "stale this many commits behind"],
  ["prune.auto", "auto prune", "cleanup", { type: "bool" }, "false", "the service removes merged, clean, idle clones"],
  [
    "prune.min_age",
    "min age",
    "cleanup",
    { type: "duration" },
    "0",
    "keep a merged clone until it is this old, e.g. 24h; 0 prunes at any age",
  ],
  [
    "trash.keep",
    "keep in trash",
    "cleanup",
    { type: "duration" },
    "1d",
    "removed clones stay in the trash this long; 0 deletes them at once",
  ],
  [
    "trash.min_free",
    "keep free",
    "cleanup",
    { type: "min_free" },
    "10%, up to 50G",
    "below this much free disk the oldest trash goes early: a size (50G) or a share (10%); 0 never",
  ],
  [
    "update.autostash",
    "autostash",
    "clones",
    { type: "bool" },
    "false",
    "clove update sets uncommitted changes aside and reapplies them after; your files only, not the team's",
  ],
  ["agents.auto_update", "update agents", "agents", { type: "bool" }, "true", "refresh agent setup on upgrade"],
];
// Settings only your own files set; clove ignores them in the team file.
const PERSONAL = new Set(["update.autostash"]);
const LAYER_IDS: Layer[] = ["all", "team", "you"];
// Suggestions "added to your config" per repo, so they leave the list.
const appliedSuggestions = new Map<string, string[]>();
const settings = new Map<string, Record<string, string>[]>();

const lifted = <T, U>(v: T | null, f: (v: T) => U): U | null => (v === null ? null : f(v));

function mockFields(r: MockRepo): FieldState[] {
  const set = settings.get(r.status.root) ?? [{}, {}, {}];
  return FIELDS.map(([key, label, section, kind, def, help]) => {
    const layers = set.map((l) => l[key] ?? null);
    const personal = PERSONAL.has(key);
    const at = [2, 1, 0].find((i) => layers[i] !== null && !(personal && i === 1));
    const resolved = key === "base" ? r.status.base : r.status.clone_root;
    return {
      key,
      label,
      section,
      kind,
      help,
      default: def === null ? "resolved" : { value: def },
      layers,
      effective: at === undefined ? (def ?? resolved) : (layers[at] as string),
      source: at === undefined ? null : LAYER_IDS[at],
      personal,
      note:
        key === "clone_root"
          ? (lifted(drift(r), driftNote) ?? null)
          : personal && layers[1] !== null
            ? `${key} is personal: the team file's value is ignored`
            : null,
    };
  });
}

function mockSet(root: string, layer: Layer, key: string, value: string | null): string {
  const f = FIELDS.find((x) => x[0] === key);
  if (!f) throw new Error(`unknown setting "${key}"`);
  const kind = f[3];
  const v = value?.trim();
  if (v !== undefined && layer === "team" && PERSONAL.has(key))
    throw new Error(`${key} is personal, so the team file can't set it: set it for you in this repo, or for all repos`);
  if (v !== undefined) {
    if (kind.type === "choice" && !kind.options.includes(v))
      throw new Error(`${key}: use one of ${kind.options.join(", ")}`);
    if (kind.type === "bool" && !["true", "false"].includes(v)) throw new Error(`${key}: use true or false`);
    if (kind.type === "int" && !/^\d+$/.test(v)) throw new Error(`${key}: use a whole number`);
    if ((kind.type === "duration" || kind.type === "seconds") && !/^\d+[smhd]?$/.test(v))
      throw new Error(`${key}: bad duration (use 30m, 12h, 2d)`);
    if (kind.type === "size" && !/^\d+[KMGTkmgt]$/.test(v)) throw new Error(`${key}: use K, M, G or T, e.g. 300G`);
    if (kind.type === "min_free" && !/^(0|\d+[KMGTkmgt](i?B)?|\d{1,2}%|100%)$/.test(v))
      throw new Error(`${key}: bad free space "${v}": use a size like 50G, a share like 10%, or 0`);
  }
  if (key === "clone_root" && v && LINUX) {
    const dir = expandHome(v);
    const what = root.startsWith(dir) ? "holds the main checkout" : NOT_EMPTY.has(dir) ? "is not empty" : null;
    if (what)
      throw new Error(
        `${dir} ${what}: on Linux clove mounts the repo's volume over that folder, which would hide its files. Pick an empty folder of its own, e.g. ${dir}/clones`,
      );
  }
  const set = settings.get(root) ?? [{}, {}, {}];
  settings.set(root, set);
  const l = set[LAYER_IDS.indexOf(layer)];
  if (v === undefined) {
    if (!(key in l)) return `${key} isn't set there`;
    delete l[key];
    return `${key} reset`;
  }
  l[key] = v;
  return `${key} = ${v}`;
}

const listeners = new Map<string, Set<(p: unknown) => void>>();
const MB = 1024 * 1024;

function emit(event: string, payload: unknown) {
  for (const cb of listeners.get(event) ?? []) cb(payload);
}

const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));
let mockFeedbackEmail: string | null = null;
// `?slow=3000` makes the git-backed reads take that long, to see loading states.
const SLOW_MS = Number(param("slow")) || 0;
const SLOW = new Set(SLOW_MS ? ["repos", "repo_status", "clones", "worktrees"] : []);
const now = () => Math.floor(Date.now() / 1000);
/** `?prslow=3000`: cleanup's PR check takes that long, to see its progress. */
const PR_SLOW_MS = Number(param("prslow")) || 0;
/** `?prsfail=1`: cleanup's GitHub lookup fails as when gh is logged out. */
const PR_FAIL = !!param("prsfail");
/**
 * `?linux=1` plays a Linux machine with no /etc/fstab line for its repos: setup
 * offers to add one, and a clone_root changed after init drifts. `?linux=noagent`:
 * pkexec finds no polkit agent, as over ssh.
 */
const LINUX = param("linux");
/** Repos /etc/fstab has a line for, and where it mounts them. */
const fstabLines = new Map<string, string>();

function fstabPlanFor(root: string, folder: string): FstabPlan | null {
  if (!LINUX || fstabLines.has(root)) return null;
  const line = `/home/ada/.clove/repos/${repoName(root)}-5d1e0c9a/pool.btrfs ${folder} btrfs loop,user,noauto,exec,user_subvol_rm_allowed 0 0`;
  return { line, folder, command: `printf '\\n%s\\n' '${line}' | sudo tee -a /etc/fstab` };
}

const expandHome = (p: string) => p.replace(/^~(?=\/|$)/, "/Users/ada").replace(/\/$/, "");
/** Folders with files in them, which Linux refuses as clone_root. */
const NOT_EMPTY = new Set(["/Users/ada", "/Users/ada/src", "/Users/ada/code", "/Users/ada/Documents"]);

/** clone_root as the config files say for the repo at `root`, else `fallback`. */
function configuredFor(root: string, fallback = `${root}.clove`): string {
  const set = settings.get(root) ?? [];
  const v = [...set].reverse().find((l) => l.clone_root)?.clone_root;
  return v ? expandHome(v) : fallback;
}

/** clone_root as the config files say, which on Linux may differ from where clones live. */
function configuredRoot(r: MockRepo): string {
  return configuredFor(r.status.root, r.status.clone_root);
}

function drift(r: MockRepo): LiveInDrift | null {
  const configured = configuredRoot(r);
  if (!LINUX || configured === r.status.clone_root) return null;
  const fstab_at = fstabLines.get(r.status.root) ?? null;
  const recreate = "`clove deinit --all` (it deletes the clones: push their work first), then `clove init`";
  return {
    configured,
    actual: r.status.clone_root,
    fstab_at,
    fix:
      fstab_at === configured
        ? `${recreate}; /etc/fstab already mounts the volume there`
        : `${recreate} in a terminal and accept the /etc/fstab line it offers; without it, udisks picks /run/media again`,
  };
}

function driftNote(d: LiveInDrift) {
  return `clones live in ${d.actual}, where the repo's volume first mounted, not in ${d.configured}. To move them: ${d.fix}`;
}

/** `?gpu=software|unknown` plays a Linux box whose WebKit paints on the CPU, or can't say. */
function mockRenderInfo(): RenderInfo {
  const gpu = param("gpu");
  if (gpu === "software")
    return {
      gpu,
      source: "webkit",
      view_transitions: false,
      reasons: ["WebKit: hardware acceleration off", "WEBKIT_DISABLE_DMABUF_RENDERER is set"],
    };
  if (gpu === "unknown") return { gpu, source: "heuristic", view_transitions: false, reasons: [] };
  return { gpu: "hardware", source: "platform", view_transitions: true, reasons: [] };
}

/** `?duslow=2000`: disk measures take seconds, to see their loading states. */
const DU_SLOW_MS = Number(param("duslow")) || 0;

/** Mirrors clove_core::repo::sanitize_name. */
function sanitizeName(s: string): string {
  return s.replace(/[^A-Za-z0-9._-]/g, "-").replace(/^[-.]+|[-.]+$/g, "");
}

/** Clones and worktrees as a PR check sees them. */
function listing(r: MockRepo) {
  return {
    checks: r.prs.filter((m) => r.clones.some((c) => c.name === m.clone)),
    worktrees: r.worktrees.map(worktreeCheck),
  };
}

function get(root: string): MockRepo {
  const r = repos.get(root);
  if (!r) throw new Error(`open ${root}: No such file or directory`);
  return r;
}

/** The other process's build for this repo; when it ends, the new image it built. */
function building(r: MockRepo) {
  return buildOf(r.status.root, () => {
    const g = r.status.golden;
    r.status.golden = g
      ? { ...g, generation: g.generation + 1, created_at: now(), age_secs: 0, behind: 0 }
      : {
          generation: 1,
          commit: "9a8b7c6d5e4f30211f0e9d8c7b6a5f4e3d2c1b0a",
          base: r.status.base,
          created_at: now(),
          timings: [],
          steps: r.status.steps.map((s) => s.name),
          dirty: false,
          failed_steps: [],
          age_secs: 0,
          behind: 0,
          image_bytes: 1280 * 1024 * 1024,
        };
    r.stale = null;
    clearCancelled(r.status.root);
  });
}

function status(r: MockRepo): RepoStatus {
  const refresh = building(r);
  const g = r.status.golden;
  const held = trash.filter((t) => t.root === r.status.root);
  return {
    ...r.status,
    live_in_drift: drift(r),
    refresh,
    freshness: g
      ? {
          age_secs: now() - g.created_at,
          behind: g.behind,
          stale: !!r.stale,
          changed_steps: r.stale ? ["pnpm"] : [],
          reason: r.stale,
          refreshing: refresh?.pid ?? null,
          cancelled_at: cancelledSince(r.status.root),
        }
      : null,
    golden: g ? { ...g, age_secs: now() - g.created_at } : null,
    clones: r.clones.length,
    mounted: r.clones.filter((c) => c.mounted).length,
    trash: {
      entries: held.length,
      bytes: held.reduce((n, t) => n + (t.bytes ?? 0), 0),
      keep_secs: KEEP,
      disk_low: false,
      min_free_bytes: 50 * 1024 * MB,
    },
  };
}

/** `trash.keep`: 1 day. */
const KEEP = 86_400;
/** Removed clones with what brings them back (`clove trash`). */
const trash: (TrashRow & { clone: CloneInfo })[] = [];

function toTrash(r: MockRepo, c: CloneInfo, by: TrashRow["by"], reason: string | null): string {
  const at = now();
  const id = `${c.name}-${at}`;
  trash.unshift({
    repo: r.status.name,
    root: r.status.root,
    id,
    name: c.name,
    path: c.path,
    branch: c.branch,
    head: c.head,
    branch_deleted: false,
    slot: null,
    at,
    by,
    reason,
    // Seeded from its live size; measured a moment later when that leaves checkpoints out.
    bytes: c.checkpoints ? undefined : c.own_bytes,
    checkpoints: c.checkpoints ?? 0,
    expires_at: at + KEEP,
    clone: c,
  });
  const own = c.own_bytes ?? c.image_bytes;
  setTimeout(() => {
    const t = trash.find((x) => x.id === id);
    if (t && t.bytes === undefined) t.bytes = own + (t.checkpoints * own) / 4;
  }, 3000);
  return id;
}

const diskUsage = (r: MockRepo) =>
  mockDiskUsage(r, trash, (name) => cpsOf(r.status.root, name), r.status.name !== "site");

const item = ({ repo: _r, root: _o, clone: _c, ...t }: TrashRow & { clone: CloneInfo }): TrashItem => t;

// Two clones already in the trash, so the sidebar's badge and the trash page have something to show.
const mono = get("/Users/ada/src/mono");
for (const [name, branch, by, reason, ago, mb, checkpoints] of [
  ["fix-login-redirect", "fix/login-redirect", "auto-prune", "PR #1423 merged", 3 * 3600, 38, 0],
  ["agent-parser", "agent/parser", "claude-hook", "agent session ended", 20 * 3600, 210, 2],
] as const) {
  const path = `${mono.status.clone_root}/${name}/mono`;
  toTrash(mono, { ...mono.clones[0], name, branch, path, own_bytes: mb * MB }, by, reason);
  Object.assign(trash[0], { at: now() - ago, expires_at: now() - ago + KEEP, checkpoints, branch_deleted: true });
}

let opSeq = 1;

type Script = { step: string; ms: number; output?: string[]; skip?: string }[];

/** Like clove: a branch with commits not in the base stays, with a warning. */
function dropBranch(
  id: string,
  r: { refs: { kind: string; name: string }[] },
  b: string,
  merged: boolean,
  base: string,
) {
  if (!merged) {
    opEvent(id, { event: "warn", message: `kept branch ${b}: it has unpushed commits not in ${base}` });
    return;
  }
  r.refs = r.refs.filter((x) => !(x.kind === "local" && x.name === b));
}

function opEvent(id: string, event: CloveEvent) {
  emit("op-event", { id, at: Date.now(), event });
}

async function play(id: string, script: Script) {
  const ev = (event: CloveEvent) => opEvent(id, event);
  for (const s of script) {
    if (s.skip) {
      ev({ event: "skip", step: s.step, reason: s.skip });
      await sleep(60);
      continue;
    }
    ev({ event: "start", step: s.step });
    const t0 = Date.now();
    if (s.output?.length) {
      const per = s.ms / (s.output.length + 1);
      for (const line of s.output) {
        await sleep(per);
        ev({ event: "output", step: s.step, line });
      }
      await sleep(per);
    } else {
      await sleep(s.ms);
    }
    ev({ event: "done", step: s.step, took: Date.now() - t0 });
  }
}

/** What `clove new` and adopting a worktree go through before setup. */
const CREATE_STEPS: Script = [
  { step: "fetch", ms: 380 },
  { step: "clone image", ms: 24 },
  { step: "mount", ms: 290 },
  { step: "checkout", ms: 170 },
];

function warmScript(r: MockRepo): Script {
  return r.status.steps.map((s) => ({
    step: `warm ${s.name}`,
    ms: s.name === "cargo" ? 3200 : s.name === "pnpm" ? 2400 : 500,
    output: s.name === "cargo" ? CARGO_OUTPUT : s.name === "pnpm" ? PNPM_OUTPUT : undefined,
  }));
}

async function runOp(id: string, op: OpRequest): Promise<unknown> {
  switch (op.kind) {
    case "new": {
      const r = get(op.root);
      // `?createFail=1`: new clones and forks fail, to see the copy shrink back.
      if (param("createFail")) {
        await sleep(900);
        throw new Error("clone image: no space left on device");
      }
      const pr = prSpec(op.branch ?? "");
      const branch = op.detach
        ? null
        : pr
          ? `pr/${pr.number}`
          : op.branch?.trim() || `swift-otter-${Math.floor(Math.random() * 90 + 10)}`;
      const name = op.name?.trim() || sanitizeName(branch ?? `detached-${Date.now() % 1000}`);
      if (r.clones.some((c) => c.name === name)) {
        await sleep(120);
        throw new Error(`a clone named \`${name}\` already exists; pick another --name`);
      }
      const heavy = /bump|deps|upgrade/.test(branch ?? "");
      await play(id, [
        ...CREATE_STEPS,
        ...r.status.steps.map((s) =>
          s.name === "pnpm" && heavy && !op.no_setup
            ? { step: "setup pnpm", ms: 1800, output: PNPM_OUTPUT }
            : { step: `setup ${s.name}`, ms: 0, skip: op.no_setup ? "--no-setup" : "unchanged since golden" },
        ),
      ]);
      const info: CloneInfo = {
        name,
        path: `${r.status.clone_root}/${name}/${r.status.name}`,
        mounted: true,
        branch,
        head: r.status.golden?.commit.slice(0, 12) ?? null,
        dirty: false,
        ahead: 0,
        behind: 0,
        image_bytes: (heavy ? 180 : 6) * MB,
        created_at: now(),
        golden_generation: r.status.golden?.generation ?? 1,
        timings: [],
        failed_steps: [],
        ...(op.group?.trim() ? { group: op.group.trim() } : {}),
      };
      r.clones.unshift(info);
      return info;
    }
    case "remove": {
      const r = get(op.root);
      const c = cloneOf(op.root, op.name);
      if (c.dirty && !op.force) {
        await sleep(150);
        throw new Error(
          `\`${op.name}\` has uncommitted changes; commit them, or \`clove rm --force ${op.name}\`: they go to the trash with the clone (restorable for 1d)`,
        );
      }
      await play(id, [
        { step: "unmount", ms: c.mounted ? 420 : 30 },
        { step: "move to trash", ms: 60 },
      ]);
      r.clones = r.clones.filter((x) => x.name !== op.name);
      if (op.force_unmount) {
        delete MOCK_HELD[op.name];
        if (c.branch) dropBranch(id, r, c.branch, true, r.status.base);
        return { trash: toTrash(r, c, "prune", r.prs.find((m) => m.clone === op.name)?.reason ?? null) };
      }
      if (op.delete_branch && c.branch) dropBranch(id, r, c.branch, !c.ahead, r.status.base);
      return { trash: toTrash(r, c, "hand", null) };
    }
    case "close": {
      const r = get(op.root);
      const c = cloneOf(op.root, op.name);
      if (c.dirty && !op.force) {
        await sleep(150);
        throw new Error(
          `\`${op.name}\` has uncommitted changes; commit them, or \`clove close --force ${op.name}\`: they go to the trash with the clone`,
        );
      }
      const check = r.prs.find((m) => m.clone === c.name);
      const pr = check?.pr ?? null;
      const was = pr?.state;
      const done: string[] = [];
      const steps = [];
      if (pr?.state === "open") steps.push({ step: "gh pr close", ms: 380 });
      steps.push({ step: "unmount", ms: c.mounted ? 420 : 30 }, { step: "move to trash", ms: 60 });
      if (c.branch && !op.keep_remote) steps.push({ step: "git push --delete", ms: 300 });
      await play(id, steps);
      if (pr?.state === "open") {
        pr.state = "closed";
        done.push(`closed PR #${pr.number}`);
      }
      r.clones = r.clones.filter((x) => x.name !== op.name);
      toTrash(r, c, "hand", pr ? `clove close: PR #${pr.number}` : "clove close");
      done.push(`moved ${c.name} to the trash: \`clove restore ${c.name}\` brings it back`);
      if (c.branch) {
        dropBranch(id, r, c.branch, true, r.status.base);
        done.push(`deleted branch ${c.branch}`);
        done.push(op.keep_remote ? `kept origin/${c.branch}` : `deleted origin/${c.branch}`);
      }
      const result: Closed = {
        clone: c.name,
        pr: pr
          ? {
              action: was === "open" ? "close" : was === "merged" ? "already_merged" : "already_closed",
              number: pr.number,
              url: pr.url,
            }
          : { action: "no_pr" },
        remote: c.branch
          ? { action: op.keep_remote ? "keep" : "delete", remote: "origin", branch: c.branch }
          : { action: "absent" },
        trashed: true,
        when_free: [],
        remote_deleted: !!c.branch && !op.keep_remote,
        done,
      };
      return result;
    }
    case "remove_worktree": {
      const r = get(op.root);
      const w = r.worktrees.find((x) => x.path === op.path);
      if (!w) throw new Error(`${op.path} is not a plain git worktree of ${r.status.name}`);
      const overridden = w.can_force && (!w.locked || op.unlock) && (w.dirty !== true || op.force);
      if (w.blocker && !overridden) {
        await sleep(120);
        throw new Error(w.blocker);
      }
      await play(id, [{ step: op.force ? "git worktree remove --force" : "git worktree remove", ms: 260 }]);
      r.worktrees = r.worktrees.filter((x) => x.path !== op.path);
      if (op.delete_branch && w.branch) dropBranch(id, r, w.branch, w.pr?.state === "merged", r.status.base);
      return null;
    }
    case "update": {
      const c = cloneOf(op.root, op.name);
      if (op.step === "abort") {
        await play(id, [{ step: "rebase --abort", ms: 200 }]);
        c.operation = undefined;
        return null;
      }
      if (op.step === "continue") {
        await play(id, [{ step: "rebase --continue", ms: 400 }]);
        c.operation = undefined;
        c.behind = 0;
        return {
          result: "updated",
          base: "origin/main",
          strategy: "rebase",
          commits: null,
          hint: null,
          failed_steps: [],
        };
      }
      const mine = settings.get(op.root) ?? [{}, {}, {}];
      const autostash = op.autostash || (mine[2]["update.autostash"] ?? mine[0]["update.autostash"]) === "true";
      if (c.dirty && !autostash)
        throw new CloveError({
          kind: "dirty",
          message: `\`${c.name}\` has uncommitted changes; commit them, or \`clove update --autostash ${c.name}\` to set them aside and reapply them after`,
        });
      const n = c.behind ?? 0;
      if (!n) return { result: "up_to_date", base: "origin/main" };
      await play(id, [
        { step: "fetch", ms: 380 },
        { step: `rebase ${c.branch} onto origin/main`, ms: 520 },
      ]);
      if (c.name.includes("billing")) {
        c.operation = "rebase";
        return { result: "conflict", base: "origin/main", strategy: "rebase", files: ["apps/web/src/billing.ts"] };
      }
      c.behind = 0;
      await play(id, [{ step: "setup pnpm", ms: 900 }]);
      return { result: "updated", base: "origin/main", strategy: "rebase", commits: n, hint: null, failed_steps: [] };
    }
    case "adopt": {
      const r = get(op.root);
      const w = r.worktrees.find((x) => x.path === op.path);
      if (!w) throw new Error(`${op.path} is not a plain git worktree of ${r.status.name}`);
      const why = w.adopt_blocker ?? (w.locked ? `${w.name} is locked` : null);
      if (why || !w.branch) {
        await sleep(120);
        throw new Error(why ?? `${w.name} is detached; a clone takes a branch`);
      }
      const name = op.name?.trim() || sanitizeName(w.branch);
      opEvent(id, { event: "info", message: `detaching ${w.name} so the clone can take ${w.branch}` });
      await play(id, [
        ...CREATE_STEPS,
        ...r.status.steps.map((s) => ({ step: `setup ${s.name}`, ms: 0, skip: "unchanged since golden" })),
      ]);
      const info: CloneInfo = {
        name,
        path: `${r.status.clone_root}/${name}/${r.status.name}`,
        mounted: true,
        branch: w.branch,
        head: w.head,
        dirty: false,
        ahead: 0,
        behind: 0,
        image_bytes: 6 * MB,
        created_at: now(),
        golden_generation: r.status.golden?.generation ?? 1,
        timings: [],
        failed_steps: [],
      };
      r.clones.unshift(info);
      r.worktrees = r.worktrees.filter((x) => x.path !== op.path);
      return info;
    }
    case "refresh": {
      const r = get(op.root);
      if (building(r)) return await followBuild(id, r);
      const g = r.status.golden as GoldenStatus;
      const own = ownBuild(op.root, ["fetch", "checkout", "setup pnpm", "index", "unmount"]);
      const run = async (script: Script) => {
        for (const s of script) {
          own.step(s.step, null);
          await play(id, [s]);
          own.step(s.step, s.ms);
        }
      };
      try {
        // About 4s, in a few visible steps. `?refreshFail=1` makes it fail after checkout.
        await run([
          { step: "fetch", ms: 700 },
          { step: "checkout", ms: 900 },
        ]);
        own.check(g.generation);
        if (param("refreshFail")) {
          throw new Error("setup pnpm failed: ERR_PNPM_OUTDATED_LOCKFILE");
        }
        await run([{ step: "setup pnpm", ms: 1500 }]);
        own.check(g.generation);
        await run([
          { step: "index", ms: 500 },
          { step: "unmount", ms: 300 },
        ]);
      } finally {
        own.done();
      }
      clearCancelled(op.root);
      opEvent(id, { event: "warn", message: `kept gen-${g.generation} until its last clone is removed` });
      r.status.golden = {
        ...g,
        generation: g.generation + 1,
        commit: Array.from({ length: 40 }, () => "0123456789abcdef"[Math.floor(Math.random() * 16)]).join(""),
        created_at: now(),
        age_secs: 0,
        behind: 0,
      };
      return r.status.golden;
    }
    case "init": {
      const name = repoName(op.root);
      const r: MockRepo = {
        status: {
          name,
          root: op.root,
          id: `${name}-5d1e0c9a`,
          state: `/Users/ada/.clove/repos/${name}-5d1e0c9a`,
          clone_root:
            LINUX && !fstabLines.has(op.root) ? `/run/media/ada/clove-${name}-5d1e0c9a` : configuredFor(op.root),
          base: "origin/main",
          backend: LINUX ? null : "asif",
          golden: null,
          steps: [
            {
              name: "pnpm",
              warm: "pnpm install",
              setup: "pnpm install --offline",
              watch: ["pnpm-lock.yaml"],
              wrap: false,
              env: {},
            },
          ],
          steps_detected: true,
        },
        clones: [],
        gc: [],
        prs: [],
        worktrees: [],
        stale: null,
        layers: [],
        refs: [{ name: "origin/main", kind: "remote", age: 600, subject: "initial commit" }],
      };
      await play(id, [
        { step: "create image", ms: 700 },
        { step: "mount", ms: 300 },
        { step: "fetch", ms: 800 },
        { step: "checkout", ms: 1400 },
        ...warmScript(r),
        { step: "index", ms: 200 },
        { step: "unmount", ms: 220 },
      ]);
      r.status.golden = {
        generation: 1,
        commit: "4e5f60718293a4b5c6d7e8f90a1b2c3d4e5f6071",
        base: "origin/main",
        created_at: now(),
        timings: [],
        steps: ["pnpm"],
        dirty: false,
        failed_steps: [],
        age_secs: 0,
        behind: 0,
        image_bytes: 910 * MB,
      };
      repos.set(op.root, r);
      return r.status.golden;
    }
    case "move_live_in": {
      const r = get(op.root);
      const d = drift(r);
      if (!d) throw new Error(`clones already live in ${r.status.clone_root}`);
      if (d.fstab_at !== d.configured) throw new Error(`can't move the clones yet: ${d.fix}`);
      const plan = deinitPlan(r);
      const risky = needsForce(plan);
      if (risky.length) {
        await sleep(300);
        throw new Error(
          `${risky.length} clones would lose work or are in use:\n${risky.map((c) => `  ${c.name}: ${risks(c).join("; ")}`).join("\n")}`,
        );
      }
      await play(id, [
        ...plan.clones.map((c) => ({ step: `remove ${c.name}`, ms: 260 })),
        { step: "delete golden", ms: 500 },
        { step: "create image", ms: 700 },
        { step: "mount", ms: 300 },
        { step: "checkout", ms: 1400 },
        ...warmScript(r),
      ]);
      r.clones = [];
      r.status.clone_root = d.configured;
      if (r.status.golden) r.status.golden = { ...r.status.golden, generation: 1, created_at: now(), age_secs: 0 };
      return r.status.golden;
    }
    case "fork": {
      const r = get(op.root);
      if (param("createFail")) {
        await sleep(900);
        throw new Error("fork: no space left on device");
      }
      const src = cloneOf(op.root, op.from);
      const free = (n: string, b: string | null) =>
        !r.clones.some((c) => c.name === n) && !r.refs.some((x) => x.kind === "local" && x.name === b);
      let name = op.name?.trim() || "";
      // As clove-core: the name minus the source's `<from>-` prefix.
      const suffix =
        name.startsWith(`${op.from}-`) && name.length > op.from.length + 1 ? name.slice(op.from.length + 1) : name;
      let branch: string | null = name ? (src.branch ? `${src.branch}-${suffix}` : name) : null;
      if (!name) {
        for (const s of "abcdefghijklmnopqrstuvwxyz") {
          const b = src.branch ? `${src.branch}-${s}` : `${op.from}-${s}`;
          if (free(`${op.from}-${s}`, b)) {
            name = `${op.from}-${s}`;
            branch = b;
            break;
          }
        }
      }
      if (!name || !free(name, branch)) {
        await sleep(120);
        throw new Error(`clone \`${name || op.from}\` already exists`);
      }
      await play(id, [
        { step: "copy image", ms: 40 },
        { step: "copy git state", ms: 30 },
        { step: "mount", ms: 650 },
        { step: "register", ms: 60 },
      ]);
      const info: CloneInfo = {
        ...src,
        name,
        branch,
        path: `${r.status.clone_root}/${name}/${r.status.name}`,
        mounted: true,
        own_bytes: 0,
        created_at: now(),
        timings: [],
        forked_from: op.from,
        checkpoints: 0,
        status_pending: false,
      };
      r.clones.unshift(info);
      if (branch) r.refs.push({ name: branch, kind: "local", age: 0, subject: "fork" });
      return info;
    }
    case "rewind": {
      const c = cloneOf(op.root, op.name);
      const list = cpsOf(op.root, op.name);
      const target = op.id ? list.find((x) => x.id === op.id) : [...list].reverse().find((x) => !x.auto);
      if (!target) throw new Error(`\`${op.name}\` has no checkpoint \`${op.id ?? "to rewind to"}\``);
      const busy = MOCK_BUSY[op.name];
      if (busy && c.mounted && !op.force) {
        await sleep(200);
        throw new CloveError({
          kind: "busy",
          message: `in use by ${busy}; close it or pass --force`,
          users: busy.split(", "),
        });
      }
      await play(id, [
        { step: "save before-rewind", ms: 60 },
        { step: "restore image", ms: 1100 },
        { step: "restore git", ms: 140 },
      ]);
      const from = c.head;
      mockCheckpoint(op.root, op.name, "before-rewind", true);
      c.head = target.head;
      c.dirty = target.id === "before-rewind";
      c.mounted = true;
      if (op.force) delete MOCK_BUSY[op.name];
      return {
        clone: op.name,
        to: target.id,
        saved: "before-rewind",
        branch_moved: c.branch && from !== target.head ? [c.branch, from] : null,
        timings: [],
        total_ms: 1300,
      };
    }
    case "deinit": {
      const r = get(op.root);
      const trashed = trash.filter((t) => t.root === op.root);
      if (!op.all) {
        if (r.clones.length)
          throw new Error(
            "remove the clones first (`clove ls`), or `clove deinit --all`: removes them, empties the trash and deinits",
          );
        if (trashed.length) throw new Error(`the trash holds ${trashed.length} removed clones`);
        await play(id, [{ step: "delete golden", ms: 500 }]);
        repos.delete(op.root);
        return null;
      }
      const plan = deinitPlan(r);
      const risky = needsForce(plan);
      if (risky.length && !op.force) {
        await sleep(300);
        throw new Error(
          `${risky.length} clones would lose work or are in use:\n${risky.map((c) => `  ${c.name}: ${risks(c).join("; ")}`).join("\n")}\ncommit and push, or stop what uses them; or pass --force`,
        );
      }
      await play(id, [
        ...plan.clones.map((c) => ({ step: `remove ${c.name}`, ms: 260 })),
        ...(trashed.length ? [{ step: "empty trash", ms: 300 }] : []),
        { step: "delete golden", ms: 500 },
      ]);
      for (const t of trashed) trash.splice(trash.indexOf(t), 1);
      repos.delete(op.root);
      repoOrder = repoOrder.filter((x) => x !== op.root);
      return {
        deinit: r.status.name,
        removed: plan.clones.map((c) => c.name),
        trash_emptied: trashed.length,
        freed_bytes: plan.bytes,
      };
    }
  }
}

/** A refresh started while another process builds: it waits, then finishes with it. */
async function followBuild(id: string, r: MockRepo) {
  const ev = (event: CloveEvent) => opEvent(id, event);
  const t0 = Date.now();
  const since = now();
  ev({ event: "start", step: WAIT_STEP });
  let said = "";
  for (;;) {
    const p = building(r);
    if (!p) break;
    const line = `\`${p.command}\` (pid ${p.pid}) is on ${p.step}`;
    if (!said) ev({ event: "info", message: `waiting for the other refresh to finish: ${line}` });
    if (line !== said) ev({ event: "output", step: WAIT_STEP, line });
    said = line;
    await sleep(250);
  }
  ev({ event: "done", step: WAIT_STEP, took: Date.now() - t0 });
  const cancelled = cancelledSince(r.status.root);
  if (cancelled != null && cancelled >= since) {
    throw new CloveError({ kind: "cancelled", message: "the refresh this one was waiting for was cancelled" });
  }
  const g = r.status.golden as GoldenStatus;
  ev({ event: "info", message: `the other refresh built gen ${g.generation}, which is fresh: nothing left to do` });
  return g;
}

function startOp(op: OpRequest): string {
  const id = `op-${Date.now()}-${opSeq++}`;
  queueMicrotask(async () => {
    emit("op-started", { id, at: Date.now(), op });
    try {
      const result = await runOp(id, op);
      emit("op-finished", { id, at: Date.now(), ok: true, error: null, result });
    } catch (e) {
      emit("op-finished", { id, at: Date.now(), ok: false, error: toCmdError(e), result: null });
    }
  });
  return id;
}

function deinitPlan(r: MockRepo): DeinitPlan {
  return {
    repo: r.status.name,
    root: r.status.root,
    clones: r.clones.map((c) => ({
      name: c.name,
      branch: c.branch,
      dirty: c.dirty,
      // A pushed PR branch is on the remote; the rest of `ahead` is only here.
      unpushed: r.prs.some((m) => m.clone === c.name && m.pr) ? 0 : (c.ahead ?? 0),
      users: MOCK_BUSY[c.name]?.split(", ") ?? [],
    })),
    trash: trash.filter((t) => t.root === r.status.root).length,
    bytes: diskUsage(r).total_bytes,
  };
}

/** Icons the mock repos "track", by repo name: a few made-up marks, none for site. */
const svg = (body: string) => `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 32 32">${body}</svg>`;
const MOCK_ICONS: Record<string, Record<string, string>> = {
  clove: {
    "brand/icon.svg": svg(
      '<rect width="32" height="32" rx="8" fill="#2f6b4f"/><circle cx="16" cy="16" r="8" fill="none" stroke="#e9f3ea" stroke-width="3.5" stroke-dasharray="38 12"/>',
    ),
    "brand/favicon.svg": svg(
      '<circle cx="16" cy="16" r="13" fill="#7a9a6a"/><path d="M16 7v18M7 16h18" stroke="#fff" stroke-width="3"/>',
    ),
    "apps/desktop/src-tauri/icons/128x128.png": svg(
      '<rect width="32" height="32" rx="7" fill="#11221a"/><path d="M9 21c3-9 11-12 14-10-2 6-8 11-14 10z" fill="#9fd4a8"/>',
    ),
  },
  mono: {
    "packages/frontend/public/apple-touch-icon.png": svg(
      '<rect width="32" height="32" rx="7" fill="#13111c"/><path d="M8 20h16l-3 4H11z M10 9h12v8H10z" fill="#c4b5fd"/>',
    ),
    "packages/frontend/public/favicon.ico": svg(
      '<rect width="32" height="32" rx="16" fill="#853bce"/><path d="M10 16h12" stroke="#fff" stroke-width="4"/>',
    ),
  },
};
const iconsOf = (root: string) => MOCK_ICONS[get(root).status.name] ?? {};

const commands: CommandHandlers = {
  ...mockGroupCommands((root) => get(root).clones),
  repos: (): RepoSummary[] =>
    laidOut(
      [...repos.values()]
        .map((r) => {
          const s = status(r);
          return {
            id: s.id,
            name: s.name,
            root: s.root,
            clones: s.clones,
            mounted: s.mounted,
            generation: s.golden?.generation ?? null,
            behind: s.golden?.behind ?? null,
            stale: !!r.stale,
            refreshing: !!s.refresh,
            prunable: r.prs.filter((m) => m.verdict === "prune" && r.clones.some((c) => c.name === m.clone)).length,
            error: null,
          };
        })
        .sort((a, b) => a.name.localeCompare(b.name)),
    ),
  repo_list: (): RepoRef[] =>
    laidOut(
      [...repos.values()]
        .map((r) => ({ id: r.status.id, name: r.status.name, root: r.status.root }))
        .sort((a, b) => a.name.localeCompare(b.name)),
    ),
  set_repo_order: (a) => {
    repoOrder = [...a.roots.filter((r) => repos.has(r)), ...repoOrder.filter((r) => !a.roots.includes(r))];
    return null;
  },
  repo_icons: (a) => Object.entries(iconsOf(a.root)).map(([path, body]) => ({ path, bytes: body.length })),
  repo_icon: (a) => {
    const body = iconsOf(a.root)[a.path];
    if (!body) throw new Error(`git doesn't track ${a.path}`);
    return { mime: "image/svg+xml", base64: btoa(body) };
  },
  set_repo_layout: (a) => {
    const named = [...a.ungrouped, ...a.groups.flatMap((g) => g.repos)].filter((r) => repos.has(r));
    const kept = repoGroups.map((g) => ({ ...g, repos: g.repos.filter((r) => !named.includes(r)) }));
    repoGroups = [];
    for (const g of [...a.groups, ...kept]) {
      const name = g.name.trim();
      if (!name || name.length > 40 || name.includes("/"))
        throw new Error("a group needs a name of 1 to 40 characters, without `/`");
      const roots = g.repos.filter(
        (r) => repos.has(r) && !repoGroups.some((x) => x.repos.includes(r)) && !a.ungrouped.includes(r),
      );
      const into = repoGroups.find((x) => x.name === name);
      if (into) into.repos.push(...roots);
      else if (roots.length) repoGroups.push({ name, repos: roots });
    }
    repoOrder = [...named, ...repoOrder.filter((r) => !named.includes(r))];
    return null;
  },
  repo_status: (a) => status(get(a.root)),
  clones: (a) => get(a.root).clones.map((c) => (c.mounted ? c : { ...c, dirty: null, ahead: null, behind: null })),
  worktrees: (a) => get(a.root).worktrees,
  refs: (a): Refs => {
    const r = get(a.root);
    return {
      base: r.status.base,
      refs: r.refs.map((x) => ({ name: x.name, kind: x.kind, date: now() - x.age, subject: x.subject })),
    };
  },
  doctor_machine: (): Check[] => machineChecks,
  doctor_repo: (a): Check[] => {
    const r = get(a.root);
    const g = r.status.golden;
    const checks: Check[] = [
      {
        name: "steps",
        level: "ok",
        detail: `${r.status.steps.map((s) => s.name).join(", ")} (${r.status.steps_detected ? "detected" : "from config"})`,
        fix: null,
      },
    ];
    if (g)
      checks.push({
        name: "golden",
        level: (g.behind ?? 0) > 200 ? "warn" : "ok",
        detail: `gen ${g.generation} at ${g.commit.slice(0, 10)} (${g.behind ?? 0} commits behind ${g.base})`,
        fix: null,
      });
    if (r.gc.length)
      checks.push({ name: "leftovers", level: "warn", detail: r.gc.join("; "), fix: "clove gc --apply" });
    return checks;
  },
  gc: (a) => {
    const r = get(a.root);
    const actions = [...r.gc];
    if (a.apply) r.gc = [];
    return actions;
  },
  mount_clone: (a) => {
    const c = cloneOf(a.root, a.name);
    c.mounted = true;
    c.dirty = false;
    c.ahead = c.ahead ?? 0;
    c.behind = c.behind ?? 0;
    return c.path;
  },
  unmount_clone: (a) => {
    const c = cloneOf(a.root, a.name);
    c.mounted = false;
    return null;
  },
  rename_clone: (a): Renamed => {
    const r = get(a.root);
    const c = cloneOf(a.root, a.name);
    const raw = a.newName;
    const to = sanitizeName(raw);
    if (!to) throw new Error(`\`${raw}\` can't be a clone name: use letters, digits, \`.\`, \`_\` and \`-\``);
    if (to === c.name) throw new Error(`\`${c.name}\` already has that name`);
    if (r.clones.some((x) => x.name === to)) throw new Error(`clone \`${to}\` already exists; pick another name`);
    // The clone someone is working in: a shell and the dev server.
    if (c.name === "feat-onboarding-checklist" && c.mounted && !a.force)
      throw new CloveError({
        kind: "in_use",
        message: `\`${c.name}\` is in use by node (vite), zsh: renaming moves its folder, so they would lose their working directory; close them, or pass --force`,
        users: ["node (vite)", "zsh"],
      });
    const from = c.name;
    const old_path = c.path;
    const old_branch = c.branch;
    let branch_note: string | null = null;
    let branch_renamed = false;
    if (!a.keepBranch && c.branch && sanitizeName(c.branch) === from) {
      const target = /^[A-Za-z0-9._/-]+$/.test(raw) && sanitizeName(raw) === to ? raw : to;
      const pushed = r.prs.some((p) => p.clone === from && p.pr);
      if (pushed)
        branch_note = `kept branch ${c.branch}: it was pushed (origin/${c.branch}), and a rename would leave that behind`;
      else if (r.clones.some((x) => x.branch === target))
        branch_note = `kept branch ${c.branch}: a branch ${target} already exists`;
      else {
        c.branch = target;
        branch_renamed = true;
      }
    }
    c.name = to;
    c.path = `${old_path.slice(0, old_path.lastIndexOf(`/${from}/`))}/${to}/${repoName(r.status.root)}`;
    for (const p of r.prs) if (p.clone === from) p.clone = to;
    return { from, old_path, old_branch, branch_renamed, branch_note, clone: c };
  },
  rename_branch: (a): Renamed => {
    const r = get(a.root);
    const c = cloneOf(a.root, a.name);
    const old_branch = c.branch;
    if (!old_branch) throw new Error(`\`${c.name}\` is detached: there is no branch to rename to ${a.branch}`);
    if (!/^[A-Za-z0-9._/-]+$/.test(a.branch) || a.branch.includes(".."))
      throw new Error(`\`${a.branch}\` is not a valid branch name`);
    if (a.branch === old_branch) throw new Error(`\`${c.name}\` already has that name and branch`);
    if (r.clones.some((x) => x.branch === a.branch)) throw new Error(`branch \`${a.branch}\` already exists`);
    const pushed = r.prs.some((p) => p.clone === c.name && p.pr) ? `origin/${old_branch}` : undefined;
    c.branch = a.branch;
    return { from: c.name, old_path: c.path, old_branch, branch_renamed: true, branch_note: null, pushed, clone: c };
  },
  discover: (a): Discovered => {
    const root = a.dir.replace(/\/$/, "");
    return { root, name: repoName(root), initialized: repos.has(root), base: "origin/main", steps: ["pnpm"] };
  },
  repo_candidates: (): RepoCandidate[] =>
    MOCK_CANDIDATES.filter(([root]) => !repos.has(root)).map(([root, branch, ago]) => ({
      root,
      name: repoName(root),
      branch,
      active: now() - ago,
    })),
  init_preview: (a): InitPreview => {
    const root = a.dir.replace(/^~/, "/Users/ada").replace(/\/$/, "");
    if (root.split("/").length < 4) throw new Error(`not inside a git repository: ${root}`);
    const name = repoName(root);
    const tauri = name === "desk";
    return {
      root,
      name,
      initialized: repos.has(root),
      base: "origin/main",
      base_found: true,
      steps: [
        { name: "mise-trust", warm: "mise trust --quiet --yes .", setup: "mise trust --quiet --yes .", tool: "mise" },
        { name: "mise", warm: "mise install --yes", setup: null, tool: "mise" },
        { name: "pnpm", warm: "pnpm install --frozen-lockfile", setup: null, tool: "pnpm" },
        ...(tauri
          ? [
              {
                name: "cargo-src-tauri",
                warm: "cd src-tauri && cargo build --workspace --all-targets && cargo build && cargo test --no-run",
                setup: null,
                tool: "cargo",
              },
            ]
          : []),
      ],
      steps_detected: true,
      nested_notes: name === "monorepo" ? MONOREPO_NOTES : [],
      copy: [".env.local"],
      exec: "mise",
      image_size: "300G",
      clone_root: configuredFor(root),
      state: `/Users/ada/.clove/repos/${name}-5d1e0c9a`,
      missing_tools: tauri ? ["cargo"] : [],
      machine: [],
      fstab: repos.has(root) ? null : fstabPlanFor(root, configuredFor(root)),
    };
  },
  fstab_plan: (a) => {
    const r = repos.get(a.dir);
    return fstabPlanFor(a.dir, r ? configuredRoot(r) : configuredFor(a.dir));
  },
  add_fstab_line: async (a): Promise<FstabOutcome> => {
    const r = repos.get(a.dir);
    const plan = fstabPlanFor(a.dir, r ? configuredRoot(r) : configuredFor(a.dir));
    if (!plan) return { outcome: "already_there" };
    // As long as a polkit password prompt stays open.
    await sleep(1200);
    if (LINUX === "noagent")
      return {
        outcome: "not_added",
        why: "no polkit authentication agent is running to ask for your password",
        command: plan.command,
      };
    fstabLines.set(a.dir, plan.folder);
    return { outcome: "added" };
  },
  repo_config: (a): RepoConfig => {
    const r = get(a.root);
    const g = r.status.golden;
    return {
      config: {
        base: r.status.base,
        clone_root: r.status.clone_root,
        image_size: "300G",
        fetch: true,
        fetch_interval: 300,
        spare: true,
        exec: "auto",
        env: {},
        steps: r.status.steps,
        step_origins: r.status.steps.map((s) =>
          s.name === "services" ? "added" : r.status.steps_detected ? "detected" : "configured",
        ),
        step_overlaps: [],
        steps_detected: r.status.steps_detected,
        nested_installs: 25,
        nested: { notes: r.status.name === "mono" ? MONOREPO_NOTES : [] },
        copy: null,
        refresh: { auto: true, max_age_secs: 86_400, max_behind: 100 },
        prune: { auto: false },
        update: { strategy: "rebase", resolver: "claude" },
        sources: [],
      },
      layers: LAYERS.map((l) => ({ label: l.label, path: l.path(r), exists: r.layers.includes(l.label) })),
      copy: r.status.name === "mono" ? ["apps/web/.env.local", "packages/api/.env"] : [],
      freshness: g
        ? {
            age_secs: now() - g.created_at,
            behind: g.behind,
            stale: !!r.stale,
            changed_steps: r.stale ? ["pnpm"] : [],
            reason: r.stale,
            refreshing: null,
          }
        : null,
      state_home: "/Users/ada/.clove",
      fields: mockFields(r),
    };
  },
  config_set: (a) => mockSet(a.root, a.layer, a.key, a.value),
  edit_config: (a) => {
    for (const r of repos.values())
      for (const l of LAYERS) if (l.path(r) === a.path && !r.layers.includes(l.label)) r.layers.push(l.label);
    return null;
  },
  agents_status: () => agentsState,
  agents_update: () => null,
  agents_set: (a) => {
    agentsState = a.install ? "installed" : "missing";
    return {
      state: agentsState,
      opencode_skipped: false,
      skipped_foreign: 0,
      skipped_links: 0,
    } satisfies AgentsSetResult;
  },
  stats: (a) => [...repos.values()].map((r) => mockStats(r.status, r.clones, a.limit)),
  schedule: () =>
    mockSchedule(
      [...repos.values()].map((r) => ({ name: r.status.name, root: r.status.root, base: r.status.base })),
      trash,
    ),
  disk_usage: async (a) => {
    // Bigger repos take longer, so the disk page fills in row by row.
    await sleep(DU_SLOW_MS ? DU_SLOW_MS * (0.4 + get(a.root).clones.length / 12) : 350);
    return diskUsage(get(a.root));
  },
  disk_usage_all: async () => {
    await sleep(DU_SLOW_MS * 2 || 500);
    const all = [...repos.values()].map(diskUsage);
    const home = 10.4 * MB;
    return {
      repos: all,
      total_bytes: all.reduce((n, u) => n + u.total_bytes, 0) + home,
      naive_bytes: all.reduce((n, u) => n + u.naive_bytes, 0) + home,
      home_bytes: home,
      disk_free: 143.6 * 1024 * MB,
      disk_total: 994.7 * 1024 * MB,
    };
  },
  disk_usage_inside: async (a) => {
    await sleep(DU_SLOW_MS * 1.5 || 700);
    const r = get(a.root);
    return mockInside(r, a.what, diskUsage(r));
  },
  history: () => [
    ...mockRemovedBranches(),
    {
      repo: "mono",
      root: "/Users/ada/src/mono",
      at: now() - 2 * 86_400,
      kind: "branch",
      name: "fix/flaky-ledger-test",
      path: "/Users/ada/src/mono",
      branch: "fix/flaky-ledger-test",
      head: "7d01e5a2c4b9",
      by: "prune",
      reason: "exact: origin/main has every file it changed, as it left them (1 file)",
      branch_deleted: true,
      restore: "git branch fix/flaky-ledger-test 7d01e5a2c4b9",
      in_trash: false,
    },
    {
      repo: "mono",
      root: "/Users/ada/src/mono",
      at: now() - 9 * 86_400,
      kind: "clone",
      name: "chore-drop-node-20",
      path: "/Users/ada/src/mono.clove/chore-drop-node-20/mono",
      branch: "chore/drop-node-20",
      head: "4be2c19d0a77",
      by: "auto-prune",
      reason: "PR #1391 merged",
      branch_deleted: true,
      restore: "git branch chore/drop-node-20 4be2c19d0a77",
      in_trash: false,
    },
    ...trash.map((t) => ({
      repo: t.repo,
      root: t.root,
      at: t.at,
      kind: "clone" as const,
      name: t.name,
      path: t.path,
      branch: t.branch,
      head: t.head,
      by: t.by,
      reason: t.reason,
      branch_deleted: t.branch_deleted,
      restore: null,
      trash: t.id,
      in_trash: true,
    })),
  ],
  trash: () => trash.map(({ clone: _c, ...t }) => t),
  trash_restore: (a) => {
    const t = trash.find((x) => x.root === a.root && (x.id === a.query || x.name === a.query));
    if (!t) throw new Error(`nothing named \`${a.query}\` in the trash`);
    const r = get(a.root);
    const name = a.asName ?? t.name;
    if (r.clones.some((c) => c.name === name))
      throw new Error(
        `can't restore \`${t.name}\` as \`${name}\`: a clone named \`${name}\` exists; \`clove restore ${t.id} --as <new-name>\` brings it back under another name`,
      );
    trash.splice(trash.indexOf(t), 1);
    const clone = { ...t.clone, name, mounted: true };
    r.clones.unshift(clone);
    return { id: t.id, from: t.name, branch_created: false, note: null, clone };
  },
  trash_purge: (a) => {
    const t = trash.find((x) => x.root === a.root && x.id === a.id);
    if (!t) throw new Error(`nothing named \`${a.id}\` in the trash`);
    trash.splice(trash.indexOf(t), 1);
    return [item(t)];
  },
  deinit_plan: async (a) => {
    await sleep(700);
    return deinitPlan(get(a.root));
  },
  trash_empty: (a) => {
    const old = trash.filter((t) => t.root === a.root && (a.olderThan === null || now() - t.at >= a.olderThan));
    for (const t of old) trash.splice(trash.indexOf(t), 1);
    return old.map(item);
  },
  resolve_in_terminal: () => null,
  service_status: () => serviceOn,
  service_set: (a) => {
    serviceOn = !!a.install;
    return serviceOn;
  },
  prs: (a) => get(a.root).prs,
  check_prs: (a) => get(a.root).prs,
  cancel_refresh: (a) => cancelBuild(a.root),
  refresh_progress: (a) => building(get(a.root)) ?? ownProgressOf(a.root),
  refresh_log: (a) => buildLog(a.root, a.lines),
  branch_candidates: (a) =>
    get(a.root)
      .refs.filter((r) => r.kind !== "tag" && !/^(main|master|HEAD)$/.test(r.name.replace(/^origin\//, "")))
      .map((r) => ({ name: r.name.replace(/^origin\//, ""), remote: r.kind === "remote" })),
  shell_status: () => shellStatus(),
  shell_install: () => {
    shellOn = true;
    return shellStatus();
  },
  cleanup_cached: (a): Cleanup | null => {
    const r = get(a.root);
    if (!r.prs.length && !r.worktrees.length) return null;
    return {
      ...listing(r),
      checked_at: now() - 180,
      leftovers: [],
      warning: null,
      removed: [],
      removed_worktrees: [],
      kept: [],
      busy: [],
      branches: mockBranchChecks(a.root),
    };
  },
  remove_branches: (a) => {
    const r = get(a.root);
    const done = mockRemoveBranches(a.root, r.status.name, a.names);
    r.refs = r.refs.filter((x) => !(x.kind === "local" && done.removed.includes(x.name)));
    return done;
  },
  cleanup: async (a): Promise<Cleanup> => {
    const r = get(a.root);
    const { checks, worktrees } = listing(r);
    if (PR_SLOW_MS && !a.apply) {
      const progress = (p: CheckProgress) => emit("cleanup-progress", { root: a.root, progress: p });
      const branches = r.clones.length + r.worktrees.length;
      if (branches) {
        progress({ stage: "git_hub", branches });
        await sleep(PR_SLOW_MS * 0.6);
      }
      const total = checks.filter((m) => m.verdict !== "keep").length;
      progress({ stage: "local", done: 0, total });
      for (let done = 1; done <= total; done++) {
        await sleep((PR_SLOW_MS * 0.4) / Math.max(total, 1));
        progress({ stage: "local", done, total });
      }
    }
    const leftovers = [...r.gc];
    const kept: string[] = [];
    const removed: string[] = [];
    const removed_worktrees: string[] = [];
    if (a.apply) {
      r.gc = [];
      for (const m of checks.filter((m) => m.verdict === "prune")) {
        if (MOCK_HELD[m.clone]) {
          kept.push(`kept ${m.clone}: ${MOCK_HELD[m.clone].reason}`);
          continue;
        }
        const c = r.clones.find((x) => x.name === m.clone);
        if (c) toTrash(r, c, "prune", m.reason);
        r.clones = r.clones.filter((c) => c.name !== m.clone);
        removed.push(m.clone);
      }
      for (const m of worktrees.filter((m) => m.verdict === "prune")) {
        r.worktrees = r.worktrees.filter((w) => w.path !== m.path);
        removed_worktrees.push(m.path);
      }
    }
    const warning = PR_FAIL
      ? "GitHub lookup failed, so only local proofs count: `gh` is not logged in to GitHub: run `gh auth login`"
      : null;
    return {
      checked_at: now(),
      leftovers,
      checks,
      worktrees,
      warning,
      removed,
      removed_worktrees,
      kept,
      busy: heldIn(r),
      branches: a.apply ? [] : mockBranchChecks(a.root),
    };
  },
  installed_apps: (): AppId[] => ["terminal", "ghostty", "iterm", "rex", "vscode", "cursor", "zed", "xcode", "goland"],
  // Screenshots can set real icons here; the app shows its glyphs without.
  app_icon: (a) => (globalThis as { __mockAppIcons?: Record<string, string> }).__mockAppIcons?.[a.id] ?? null,
  open_in: () => null,
  machines: () => machines,
  machine_save: (a) => {
    machines = [...machines.filter((m) => m.name !== (a.previous ?? a.machine.name)), a.machine];
    return machines;
  },
  machine_remove: (a) => {
    machines = machines.filter((m) => m.name !== a.name);
    return machines;
  },
  machine_connect: async (a) => {
    await sleep(400);
    if (!machines.some((m) => m.name === a.name)) throw new Error(`no machine named ${a.name}`);
    return { protocol: 1, version: "0.1.37", os: "linux", host: a.name, home: "/home/me" };
  },
  machine_install: async () => {
    await sleep(1500);
    return machines;
  },
  set_active_machine: () => null,
  open_url: (a) => {
    window.open(a.url, "_blank");
    return null;
  },
  feedback_defaults: async () => {
    await sleep(250);
    return {
      email: mockFeedbackEmail,
      details: `clove ${mockAppVersion()} (app)\nos: macOS 26.3 arm64\nrepos: 3\ndisk images: ASIF via diskutil (macOS 26+)\ngit: 2.50.1\ndoctor: 6 ok, 1 warning (agents)`,
    };
  },
  send_feedback: async (a) => {
    await sleep(900);
    // `fail` in the message shows the error state.
    if (/\bfail\b/.test(a.feedback.message)) {
      throw new Error("couldn't reach feedback.clove.fast. Check your connection and try again");
    }
    mockFeedbackEmail = a.feedback.email;
    return 1;
  },
  open_welcome: () => {
    window.open("/welcome/index.html", "_blank");
    return null;
  },
  copy_text: async (a) => {
    await navigator.clipboard?.writeText(a.text).catch(() => undefined);
    return null;
  },
  start_op: (a) => startOp(a.op),
  upgrade_status: () => mockUpgrade(),
  render_info: () => mockRenderInfo(),
  check_upgrade: () => mockUpgrade(),
  clear_upgrade_error: () => null,
  upgrade_cli: async () => {
    await sleep(600);
    for (const [step, took] of [
      ["update tap", 780],
      ["upgrade clove", 2400],
      ["restart service", 190],
    ] as const) {
      emit("upgrade-progress", { event: "start", step });
      await sleep(took);
      emit("upgrade-progress", { event: "done", step, took });
    }
    await sleep(400);
    return { from: "0.1.22", to: MOCK_LATEST, app: false, app_ready: MOCK_LATEST };
  },
  start_upgrade: () => {
    try {
      sessionStorage.setItem("clove-mock-upgraded", "1");
    } catch {}
    setTimeout(() => location.reload(), 1500);
    return null;
  },
  restart_app: () => {
    location.reload();
    return null;
  },
  open_release: (a) => {
    window.open(a.url, "_blank");
    return null;
  },
  open_main: () => null,
  hide_popover: () => null,
  quit: () => null,
  forget_cache: () => null,
  clone_diff: (a) => {
    // `?diff=<url>`: a real clove_core::CloneDiff as JSON, to try the view on a real branch.
    const src = param("diff");
    if (src) return fetch(src).then((r) => r.json());
    const c = get(a.root).clones.find((x) => x.name === a.name);
    const dirty = !!(c?.dirty || c?.ahead);
    return {
      base: "origin/main",
      merge_base: "a41c0e9d3b7f",
      patch: dirty ? MOCK_PATCH : "",
      truncated: false,
      skipped: [],
      attrs: dirty ? MOCK_ATTRS : [],
      packages: dirty ? MOCK_PACKAGES : [],
    };
  },
  clone_file: () => "",
  clone_image: () => null,
  session_sources: () => mockSources,
  clone_sessions: (a) => {
    const root = a.root;
    return mockSessions(
      root,
      get(root).clones.map((c) => c.name),
    );
  },
  setup_suggestions: (a) => {
    const r = get(a.root);
    const applied = appliedSuggestions.get(a.root) ?? [];
    const all = mockSuggestions(
      a.root,
      repoName(a.root),
      r.clones.map((c) => c.name),
    );
    return { ...all, suggestions: all.suggestions.filter((s) => !applied.includes(s.name)) };
  },
  apply_suggestion: (a) => {
    appliedSuggestions.set(a.root, [...(appliedSuggestions.get(a.root) ?? []), a.name]);
    return `/Users/ada/.config/clove/repos/${repoName(a.root)}.toml`;
  },
  session_conversation: (a) => mockConversation(a.id, a.end, a.limit, a.start),
  session_paths: (a) => mockPaths(a.cwd, a.paths),
  session_watch: (a) => {
    mockWatch(a.id, (p) => emit("conversation-appended", p));
    return null;
  },
  session_unwatch: (a) => {
    mockUnwatch(a.id);
    return null;
  },
  resume_session: async (a) => {
    await sleep(300);
    return `cd ~/src/mono && claude --resume ${a.id}`;
  },
  clone_processes: (a) => {
    const root = a.root;
    return Object.fromEntries(
      get(root).clones.map((c) => [c.name, c.mounted ? (procs.get(`${root}\0${c.name}`) ?? []) : []]),
    );
  },
  stop_processes: async (a) => {
    const root = a.root;
    const name = a.name;
    const key = `${root}\0${name}`;
    const list = procs.get(key) ?? [];
    const want = a.pids ?? list.map((p) => p.pid);
    const refused = want
      .map((pid) => ({ pid, p: list.find((x) => x.pid === pid) }))
      .filter(({ p }) => !p || p.keep)
      .map(({ pid, p }) => ({ pid, reason: p?.keep ?? `not using ${name}` }));
    const stopped = want.filter((pid) => !refused.some((r) => r.pid === pid));
    await sleep(600);
    procs.set(
      key,
      list.filter((p) => !stopped.includes(p.pid)),
    );
    // A removal waiting on them goes now, as clove's does.
    const r = get(root);
    const c = r.clones.find((x) => x.name === name);
    const removed = c?.removing_when_free && !procs.get(key)?.length ? [name] : [];
    if (removed.length) r.clones = r.clones.filter((x) => x.name !== name);
    return { stopped, running: [], refused, removed };
  },
  list_checkpoints: (a) => {
    cloneOf(a.root, a.name);
    return cpsOf(a.root, a.name).map((cp) => ({
      ...cp,
      // Grows as the clone drifts away from it.
      own_bytes: cp.own_bytes || Math.round(((now() - cp.created_at) / 60) * 0.4 * MB),
    }));
  },
  clone_env: (a) => {
    const c = cloneOf(a.root, a.name);
    const vars = {
      CLOVE_BRANCH: c.branch ?? "",
      CLOVE_CLONE: c.name,
      CLOVE_ID: c.id ?? "",
      CLOVE_PATH: c.path,
      CLOVE_PORT_OFFSET: String(c.port_offset ?? 0),
      CLOVE_REPO: get(a.root).status.name,
    };
    return Object.entries(vars)
      .map(([k, v]) => `export ${k}='${v}'\n`)
      .join("");
  },
  checkpoint_clone: (a) => mockCheckpoint(a.root, a.name, a.label),
  drop_checkpoint: (a) => {
    const root = a.root;
    const name = a.name;
    checkpoints.set(
      cpKey(root, name),
      cpsOf(root, name).filter((x) => x.id !== a.id),
    );
    syncCount(root, name);
    return null;
  },
};

// Repos "on disk" the add-repo dialog offers: root, branch, seconds since last use.
const MOCK_CANDIDATES: [string, string | null, number][] = [
  ["/Users/ada/src/api", "main", 900],
  ["/Users/ada/code/desk", "feat/tray-menu", 3 * 3600],
  ["/Users/ada/Documents/Dev/monorepo", "main", 2 * 86_400],
  ["/Users/ada/projects/notes", null, 40 * 86_400],
];

export const mockBackend = {
  async invoke<T>(cmd: string, args: Record<string, unknown> = {}): Promise<T> {
    const f = commands[cmd as Command] as ((a: unknown) => unknown) | undefined;
    if (!f) throw new Error(`mock: unknown command ${cmd}`);
    await sleep(
      SLOW.has(cmd)
        ? SLOW_MS
        : cmd === "clones" || cmd === "doctor_repo"
          ? 90
          : cmd === "cleanup" || cmd === "repo_candidates"
            ? 400
            : cmd === "init_preview"
              ? 150
              : 25,
    );
    return (await f(args)) as T;
  },
  async listen<T>(event: string, cb: (p: T) => void) {
    let set = listeners.get(event);
    if (!set) {
      set = new Set();
      listeners.set(event, set);
    }
    const fn = cb as (p: unknown) => void;
    set.add(fn);
    return () => set.delete(fn);
  },
};

export async function mockPickFolder(title: string): Promise<string | null> {
  await sleep(150);
  return title.includes("clones") ? "/Users/ada/clones" : "/Users/ada/src/api";
}
