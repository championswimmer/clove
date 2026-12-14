// `clove du` for the browser mock: the mock repos' clones, spare and trash,
// with copy-on-write sharing counted once, as clove-core reports it.
import type { Checkpoint, Inside, InsideEntry, RepoUsage, Split, TrashRow, UsageItem } from "@/lib/types";
import type { MockRepo } from "./fixtures";

const MB = 1024 * 1024;
const GB = 1024 * MB;

/** Golden image sizes: the fixtures' are a few GB, a warmed monorepo is more. */
const GOLDEN: Record<string, number> = { mono: 15.2 * GB, clove: 4.6 * GB, site: 2.1 * GB };
/** Turns the fixtures' small checkpoint and trash sizes into what used ones hold. */
const SCALE: Record<string, number> = { mono: 12, clove: 7, site: 10 };

/** Stable pseudo-random 0..1 per name, so numbers don't jump between calls. */
function hash(s: string): number {
  let h = 2166136261;
  for (const ch of s) h = Math.imul(h ^ ch.charCodeAt(0), 16777619);
  return ((h >>> 0) % 10_000) / 10_000;
}

/** `?split=approximate|unknown` shows how the app treats a split it can't trust. */
const SPLIT = (new URLSearchParams(globalThis.location?.search).get("split") as Split | null) ?? "exact";

const METHOD: Record<Split, string> = {
  exact:
    "each image file's physical blocks on the APFS volume (F_LOG2PHYS_EXT), merged so a block shared by clones counts once",
  approximate:
    "the pool image's allocated size, split by btrfs quota groups: right for clones that share nothing but the golden image",
  unknown: "the pool image's allocated size; btrfs quotas are off, so how it splits between clones is unknown",
};

export function mockDiskUsage(
  r: MockRepo,
  trash: TrashRow[],
  checkpoints: (name: string) => Checkpoint[],
  spare: boolean,
): RepoUsage {
  const name = r.status.name;
  const scale = SCALE[name] ?? 10;
  const golden = GOLDEN[name] ?? (r.status.golden?.image_bytes ?? 0) * 2;
  const items: UsageItem[] = [];
  if (r.status.golden) {
    items.push({
      kind: "golden",
      name: `golden image (gen-${r.status.golden.generation})`,
      bytes: golden,
      referenced_bytes: golden,
      shared_with_golden: 0,
      freed_bytes: Math.round(golden * 0.035),
      path: r.status.root,
    });
  }
  const clones: UsageItem[] = r.clones.map((c) => {
    const cps = checkpoints(c.name).map((cp) => ({ id: cp.id, own_bytes: cp.own_bytes * scale }));
    // A clone's own blocks grow with its changes, and its build outputs on top.
    const mb = (c.own_bytes ?? 8 * MB) / MB;
    const own = Math.min(3.9 * GB, (0.08 + Math.sqrt(mb) * 0.13) * GB * (0.85 + hash(c.name) * 0.3));
    const bytes = Math.round(own + cps.reduce((n, cp) => n + cp.own_bytes, 0));
    const shared = Math.round(golden * (0.55 + hash(`${c.name}/g`) * 0.3));
    return {
      kind: "clone",
      name: c.name,
      bytes,
      referenced_bytes: bytes + shared,
      shared_with_golden: shared,
      freed_bytes: bytes,
      path: c.path,
      ...(cps.length ? { checkpoints: cps } : {}),
    };
  });
  items.push(...clones.sort((a, b) => b.bytes - a.bytes));
  if (spare && r.status.golden) {
    const own = Math.round(golden * 0.019);
    items.push({
      kind: "spare",
      name: "spare",
      bytes: own,
      referenced_bytes: own + Math.round(golden * 0.96),
      shared_with_golden: Math.round(golden * 0.96),
      freed_bytes: own,
    });
  }
  for (const t of trash.filter((t) => t.root === r.status.root)) {
    const own = Math.round(t.bytes * 8);
    const shared = Math.round(golden * 0.74);
    items.push({
      kind: "trash",
      name: t.name,
      bytes: own,
      referenced_bytes: own + shared,
      shared_with_golden: shared,
      freed_bytes: own,
      id: t.id,
    });
  }
  // Clones made from an older golden image still share its blocks with each other.
  const older = r.clones.filter((c) => c.golden_generation !== r.status.golden?.generation).length;
  if (older >= 2) {
    const b = Math.round(older * 61 * MB);
    items.push(fixed("shared", "shared by clones, not in the golden image", b));
  }
  items.push(fixed("state", "records and git state", 640 * 1024 + r.clones.length * 18 * 1024));
  items.push(fixed("logs", "logs", 68 * 1024));

  const total = items.reduce((n, i) => n + i.bytes, 0);
  const naive = items.reduce((n, i) => n + i.referenced_bytes, 0);
  return {
    repo: name,
    root: r.status.root,
    backend: r.status.backend,
    total_bytes: total,
    naive_bytes: naive,
    split: SPLIT,
    method: METHOD[SPLIT],
    items:
      SPLIT === "unknown"
        ? items.map((i) => ({ ...i, bytes: 0, shared_with_golden: 0, freed_bytes: null }))
        : SPLIT === "approximate"
          ? items.map((i) => (i.kind === "shared" ? { ...i, bytes: 0 } : i))
          : items,
    state: r.status.state,
    measured_at: Math.floor(Date.now() / 1000) - 20,
    took_ms: 1180 + hash(name) * 600,
  };
}

function fixed(kind: UsageItem["kind"], name: string, bytes: number): UsageItem {
  return { kind, name, bytes, referenced_bytes: bytes, shared_with_golden: 0, freed_bytes: null };
}

/** Top-level folders per repo, as weights of a worktree's size. */
const LAYOUT: Record<string, [string, number][]> = {
  mono: [
    ["node_modules/", 0.34],
    ["target/", 0.31],
    ["apps/", 0.14],
    ["packages/", 0.11],
    [".turbo/", 0.035],
    ["services/", 0.03],
    ["docs/", 0.008],
    ["pnpm-lock.yaml", 0.002],
    ["infra/", 0.004],
    [".github/", 0.0004],
    ["README.md", 0.0001],
  ],
  clove: [
    ["target/", 0.71],
    ["apps/", 0.24],
    ["site/", 0.035],
    ["crates/", 0.003],
    ["Cargo.lock", 0.0001],
    ["docs/", 0.0001],
  ],
  site: [
    ["node_modules/", 0.62],
    [".next/", 0.21],
    ["public/", 0.11],
    ["src/", 0.02],
    ["content/", 0.012],
    ["package.json", 0.0001],
  ],
};

export function mockInside(r: MockRepo, what: string, usage: RepoUsage): Inside {
  const name = r.status.name;
  const golden = usage.items.find((i) => i.kind === "golden");
  const clone = usage.items.find((i) => i.kind === "clone" && i.name === what);
  if (what !== "main" && what !== "golden" && !clone) throw new Error(`no clone named \`${what}\``);
  const git = (0.9 + hash(name) * 0.6) * GB;
  const base =
    what === "main"
      ? (golden?.bytes ?? 2 * GB) * 1.3
      : what === "golden"
        ? (golden?.bytes ?? 0) * 0.97
        : (clone?.referenced_bytes ?? 0) * 0.98;
  const work = Math.max(0, base - git);
  const layout = LAYOUT[name] ?? LAYOUT.site;
  const entries: InsideEntry[] = layout.map(([n, w]) => {
    const jitter = 0.85 + hash(`${what}/${n}`) * 0.3;
    const bytes = Math.round(work * w * jitter);
    return { name: n, bytes, files: n.endsWith("/") ? Math.max(3, Math.round(bytes / (180 * 1024))) : 1 };
  });
  entries.push({ name: ".git", bytes: what === "main" ? Math.round(git) : 4096, files: what === "main" ? 6800 : 1 });
  entries.sort((a, b) => b.bytes - a.bytes);
  const bytes = entries.reduce((n, e) => n + e.bytes, 0);
  const by = (pick: (e: string) => boolean) =>
    entries.filter((e) => pick(e.name)).reduce((n, e) => n + e.bytes * (e.name === "apps/" ? 0.4 : 1), 0);
  const nm = by((n) => n === "node_modules/" || n === "apps/");
  const target = by((n) => n === "target/");
  const build = by((n) => n === ".next/" || n === ".turbo/");
  const gitB = by((n) => n === ".git");
  const kinds = [
    { name: "node_modules", bytes: Math.round(nm), files: 0 },
    { name: "target", bytes: Math.round(target), files: 0 },
    { name: "build output", bytes: Math.round(build), files: 0 },
    { name: ".git", bytes: Math.round(gitB), files: 0 },
  ].filter((k) => k.bytes > 0);
  kinds.push({ name: "everything else", bytes: Math.max(0, bytes - kinds.reduce((n, k) => n + k.bytes, 0)), files: 0 });
  kinds.sort((a, b) => b.bytes - a.bytes);
  return {
    what,
    path:
      what === "main" ? r.status.root : what === "golden" ? `${r.status.state}/spare/mnt/${name}` : (clone?.path ?? ""),
    bytes,
    files: entries.reduce((n, e) => n + e.files, 0),
    ...(clone ? { volume_used: Math.round(bytes * 0.94) } : {}),
    entries,
    kinds,
    ...(what === "main"
      ? { note: "the main checkout: yours, not clove's" }
      : what === "golden"
        ? { note: "read through the spare, a mounted copy of the golden image" }
        : {}),
    took_ms: 400 + hash(what) * 500,
  };
}
