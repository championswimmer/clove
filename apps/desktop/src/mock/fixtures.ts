// Realistic state for the browser build: three repos on a dev laptop.

import type {
  AttentionReason,
  Check,
  Checkpoint,
  CloneInfo,
  GoldenStatus,
  MergeCheck,
  OtherWorktree,
  Pr,
  RepoStatus,
  Step,
  WorktreeCheck,
} from "@/lib/types";

const now = () => Math.floor(Date.now() / 1000);
const MB = 1024 * 1024;
const GB = 1024 * MB;

export type MockRepo = {
  status: Omit<RepoStatus, "clones" | "mounted">;
  clones: CloneInfo[];
  gc: string[];
  /** Last PR check per clone. */
  prs: MergeCheck[];
  /** Plain git worktrees clove didn't make. */
  worktrees: OtherWorktree[];
  /** Why the golden image is stale, or null when fresh. */
  stale: string | null;
  /** Config files that exist (by layer label). */
  layers: string[];
  refs: { name: string; kind: "local" | "remote" | "tag"; age: number; subject: string }[];
};

const pnpm: Step = {
  name: "pnpm",
  warm: "pnpm install --frozen-lockfile",
  setup: "pnpm install --offline --frozen-lockfile",
  watch: ["pnpm-lock.yaml"],
  wrap: false,
  env: {},
};
const cargo: Step = {
  name: "cargo",
  warm: "cargo build --workspace",
  setup: "cargo build --workspace",
  watch: ["Cargo.lock", "rust-toolchain.toml"],
  wrap: true,
  env: {},
};
const direnv: Step = {
  name: "direnv",
  warm: "direnv allow . && direnv exec . true",
  setup: "direnv allow .",
  watch: [".envrc", "flake.lock"],
  wrap: false,
  env: {},
};

// What clove-core really sends for a step that always runs: no watch, no env,
// no wrap (defaults are left out). Keeps the mock honest about that shape.
const miseTrust = { name: "mise-trust", setup: "mise trust --quiet --yes ." } as unknown as Step;

function check(
  clone: string,
  branch: string | null,
  verdict: MergeCheck["verdict"],
  reason: string,
  pr: { number: number; state: "open" | "merged" | "closed"; attention?: Pr["attention"] } | null,
  ownMb: number,
): MergeCheck {
  return {
    clone,
    branch,
    head: "8f3c2a1e9b7d",
    pr: pr && { ...pr, head_oid: "8f3c2a1e9b7d", title: "", url: `https://github.com/ada/mono/pull/${pr.number}` },
    verdict,
    reason,
    own_bytes: ownMb * MB,
  };
}

function worktree(p: Partial<OtherWorktree> & Pick<OtherWorktree, "name" | "path">): OtherWorktree {
  return {
    branch: null,
    head: "5a6b7c8d9e0f",
    locked: false,
    lock_reason: null,
    prunable: null,
    missing: false,
    dirty: false,
    detached_commits: null,
    pr: null,
    blocker: null,
    ...p,
  };
}

/** What a PR check says about a plain worktree (mirrors classify_worktree). */
export function worktreeCheck(w: OtherWorktree): WorktreeCheck {
  const base = { name: w.name, path: w.path, branch: w.branch, head: w.head, pr: w.pr };
  if (!w.branch) return { ...base, verdict: "keep", reason: "detached, no PR" };
  if (!w.pr) return { ...base, verdict: "keep", reason: "no PR" };
  if (w.pr.state !== "merged") return { ...base, verdict: "keep", reason: `PR #${w.pr.number} ${w.pr.state}` };
  const merged = `PR #${w.pr.number} merged`;
  if (w.locked) return { ...base, verdict: "review", reason: `${merged}, but locked` };
  if (w.dirty) return { ...base, verdict: "review", reason: `${merged}, but has uncommitted changes` };
  return { ...base, verdict: "prune", reason: merged };
}

function golden(p: Partial<GoldenStatus> & Pick<GoldenStatus, "generation" | "commit">): GoldenStatus {
  const age = p.age_secs ?? 3 * 3600;
  return {
    base: "origin/main",
    created_at: now() - age,
    timings: [],
    steps: [],
    dirty: false,
    failed_steps: [],
    age_secs: age,
    behind: 0,
    image_bytes: GB,
    ...p,
  };
}

function clone(repo: string, p: Partial<CloneInfo> & Pick<CloneInfo, "name"> & { age: number }): CloneInfo {
  const { age, ...rest } = p;
  return {
    path: `/Users/ada/src/${repo}.clove/${p.name}/${repo}`,
    mounted: true,
    branch: null,
    head: "8f3c2a1e9b7d",
    dirty: false,
    ahead: 0,
    behind: 0,
    image_bytes: 64 * MB,
    created_at: now() - age,
    golden_generation: 14,
    timings: [
      { step: "fetch", ms: 412 },
      { step: "clone image", ms: 21 },
      { step: "mount", ms: 284 },
      { step: "checkout", ms: 171 },
    ],
    failed_steps: [],
    ...rest,
  };
}

export function seed(): Map<string, MockRepo> {
  const repos = new Map<string, MockRepo>();
  repos.set("/Users/ada/src/mono", {
    status: {
      name: "mono",
      root: "/Users/ada/src/mono",
      id: "mono-3fa81c02",
      state: "/Users/ada/.clove/repos/mono-3fa81c02",
      clone_root: "/Users/ada/src/mono.clove",
      base: "origin/main",
      backend: "asif",
      golden: golden({
        generation: 14,
        commit: "8f3c2a1e9b7d4c0fa1e2b3c4d5e6f708192a3b4c",
        age_secs: 3 * 3600 + 840,
        behind: 23,
        image_bytes: 6.8 * GB,
        steps: ["pnpm", "cargo", "direnv"],
        timings: [
          { step: "fetch", ms: 2140 },
          { step: "clone golden", ms: 34 },
          { step: "mount", ms: 402 },
          { step: "checkout", ms: 14_210 },
          { step: "warm pnpm", ms: 96_380 },
          { step: "warm cargo", ms: 212_900 },
          { step: "warm direnv", ms: 8_120 },
          { step: "index", ms: 1_830 },
          { step: "unmount", ms: 610 },
        ],
      }),
      steps: [miseTrust, pnpm, cargo, direnv],
      steps_detected: false,
    },
    clones: [
      clone("mono", {
        name: "feat-onboarding-checklist",
        own_bytes: 36 * MB,
        branch: "feat/onboarding-checklist",
        dirty: true,
        ahead: 0,
        image_bytes: 48 * MB,
        age: 50 * 60,
        head: "8f3c2a1e9b7d",
        checkpoints: 2,
        port_offset: 10,
        id: "3fa2c91b",
        group: "onboarding",
      }),
      // A fork of the one above (`clove fork`), trying another approach.
      clone("mono", {
        name: "feat-onboarding-checklist-a",
        own_bytes: 3 * MB,
        branch: "feat/onboarding-checklist-a",
        dirty: true,
        ahead: 1,
        image_bytes: 48 * MB,
        age: 6 * 60,
        head: "2b9e41c07a5d",
        forked_from: "feat-onboarding-checklist",
        group: "onboarding",
      }),
      // Four more tries at the same checklist: five forks in all.
      ...(["b", "c", "d", "e"] as const).map((x, i) =>
        clone("mono", {
          name: `feat-onboarding-checklist-${x}`,
          own_bytes: (2 + i) * MB,
          branch: `feat/onboarding-checklist-${x}`,
          dirty: i % 2 === 0,
          ahead: 1,
          image_bytes: 48 * MB,
          age: (5 - i) * 60,
          head: "2b9e41c07a5d",
          forked_from: "feat-onboarding-checklist",
          group: "onboarding",
        }),
      ),
      // Modified, on the previous image: amber, a little muted.
      clone("mono", {
        name: "hotfix-cache-headers",
        own_bytes: 5 * MB,
        branch: "hotfix/cache-headers",
        dirty: true,
        ahead: 1,
        behind: 9,
        image_bytes: 64 * MB,
        age: 22 * 3600,
        golden_generation: 13,
        head: "6e7f8091a2b3",
        group: "cache",
      }),
      // A long name: its label is cut to fit, and shows in full on hover.
      clone("mono", {
        name: "spike-search-indexer-rewrite-with-incremental-segments",
        own_bytes: 12 * MB,
        branch: "spike/search-indexer-rewrite-with-incremental-segments",
        ahead: 6,
        image_bytes: 64 * MB,
        age: 70 * 60,
        head: "4d5e6f708192",
      }),
      // Two forks of a clone made from the previous image: they age with it.
      ...(["a", "b"] as const).map((x, i) =>
        clone("mono", {
          name: `chore-bump-vite-${x}`,
          own_bytes: (3 + i) * MB,
          branch: `chore/bump-vite-${x}`,
          ahead: 3,
          behind: 11,
          image_bytes: 1.2 * GB,
          age: (20 - i) * 3600,
          golden_generation: 13,
          head: "0d1e2f3a4b5c",
          forked_from: "chore-bump-vite",
          // Filed apart from its parent: the map and the list show it with a dot.
          ...(x === "a" ? { group: "onboarding" } : {}),
        }),
      ),
      // A chain three forks deep: each one forked from the last.
      ...(["fix-cache-stampede-a", "fix-cache-stampede-a-a", "fix-cache-stampede-a-a-a"] as const).map((name, i) =>
        clone("mono", {
          name,
          own_bytes: (4 + i) * MB,
          branch: `fix/cache-stampede${"-a".repeat(i + 1)}`,
          ahead: 2 + i,
          image_bytes: 96 * MB,
          age: (30 - i * 8) * 60,
          head: "a90e3f1c7d22",
          forked_from: i ? `fix-cache-stampede${"-a".repeat(i)}` : "fix-cache-stampede",
          group: "cache",
        }),
      ),
      clone("mono", {
        name: "review-pr-1432",
        own_bytes: 9 * MB,
        branch: null,
        head: "c41d07be22a9",
        image_bytes: 12 * MB,
        age: 22 * 60,
        // Removed while a forgotten shell in a detached tmux session sat in it.
        removing_when_free: true,
      }),
      clone("mono", {
        name: "fix-cache-stampede",
        own_bytes: 96 * MB,
        branch: "fix/cache-stampede",
        ahead: 1,
        image_bytes: 96 * MB,
        age: 38 * 60,
        head: "a90e3f1c7d22",
        group: "cache",
      }),
      clone("mono", {
        name: "feat-billing-v2",
        own_bytes: 412 * MB,
        branch: "feat/billing-v2",
        dirty: true,
        ahead: 4,
        behind: 2,
        image_bytes: 412 * MB,
        age: 2 * 3600 + 600,
        head: "5b6c7d8e9f01",
        timings: [
          { step: "fetch", ms: 388 },
          { step: "clone image", ms: 19 },
          { step: "mount", ms: 301 },
          { step: "checkout", ms: 240 },
          { step: "setup pnpm", ms: 6_820 },
        ],
      }),
      // Shares "billing" with feat-billing-v2: the app suggests grouping them.
      clone("mono", {
        name: "fix-billing-rounding",
        own_bytes: 7 * MB,
        branch: "fix/billing-rounding",
        ahead: 1,
        image_bytes: 64 * MB,
        age: 4 * 3600,
        head: "77ab12cd34ef",
      }),
      // Merged, but a terminal tab is still open in it: cleanup keeps it.
      clone("mono", {
        name: "docs-api-guide",
        own_bytes: 9 * MB,
        branch: "docs/api-guide",
        ahead: 1,
        behind: 4,
        image_bytes: 1.2 * GB,
        age: 30 * 3600,
        golden_generation: 13,
        head: "4c5d6e7f8a9b",
      }),
      clone("mono", {
        name: "chore-bump-vite",
        own_bytes: 22 * MB,
        branch: "chore/bump-vite",
        ahead: 2,
        behind: 11,
        image_bytes: 1.2 * GB,
        age: 26 * 3600,
        golden_generation: 13,
        head: "0d1e2f3a4b5c",
      }),
      clone("mono", {
        name: "release-2.14",
        own_bytes: 160 * MB,
        branch: "release/2.14",
        ahead: 0,
        behind: 31,
        image_bytes: 160 * MB,
        age: 3 * 86_400,
        golden_generation: 12,
        failed_steps: ["cargo"],
        head: "77aa88bb99cc",
      }),
      clone("mono", {
        name: "exp-streaming-ssr",
        own_bytes: 1.4 * GB,
        branch: "exp/streaming-ssr",
        mounted: false,
        dirty: null,
        ahead: null,
        behind: null,
        image_bytes: 2.3 * GB,
        age: 6 * 86_400,
        golden_generation: 11,
        head: "e1f2a3b4c5d6",
      }),
    ],
    gc: ["remove old golden gen-13", "remove empty mount point /Users/ada/src/mono.clove/spike-wasm"],
    worktrees: [
      worktree({
        name: "mono-docs-rewrite",
        path: "/Users/ada/src/mono-docs-rewrite",
        branch: "ada/docs-rewrite",
        pr: { number: 1433, state: "merged", head_oid: "5a6b7c8d9e0f", title: "", url: "" },
      }),
      worktree({
        name: "mono-agent-search",
        path: "/Users/ada/src/mono-agent-search",
        branch: "agent/search-index",
        dirty: true,
        pr: { number: 1446, state: "open", head_oid: "5a6b7c8d9e0f", title: "", url: "" },
        blocker: "mono-agent-search has uncommitted changes",
        changes: [" M packages/search/src/index.ts", "?? packages/search/notes.md"],
        changes_total: 2,
        can_force: true,
      }),
      worktree({
        name: "mono-deploy",
        path: "/Users/ada/src/mono-deploy",
        locked: true,
        lock_reason: "deploy runner",
        detached_commits: 0,
        blocker: "mono-deploy is locked (deploy runner)",
        can_force: true,
      }),
    ],
    prs: [
      check("chore-bump-vite", "chore/bump-vite", "prune", "PR #1428 merged", { number: 1428, state: "merged" }, 22),
      check("docs-api-guide", "docs/api-guide", "prune", "PR #1437 merged", { number: 1437, state: "merged" }, 9),
      check(
        "fix-cache-stampede",
        "fix/cache-stampede",
        "keep",
        "PR #1441 open",
        {
          number: 1441,
          state: "open",
          attention: {
            reasons: [{ kind: "checks_failing", jobs: ["rust-linux"] }, { kind: "changes_requested" }],
            summary: "CI failing in rust-linux; review requests changes",
          },
        },
        96,
      ),
      check(
        "feat-billing-v2",
        "feat/billing-v2",
        "review",
        "PR #1402 merged, but 2 commits after it",
        { number: 1402, state: "merged" },
        412,
      ),
      check("release-2.14", "release/2.14", "keep", "no PR", null, 160),
    ],
    stale: "pnpm inputs changed in 2 commits",
    layers: ["you, this repo"],
    refs: [
      { name: "main", kind: "local", age: 3600, subject: "Merge pull request #1440 from feat/ledger-export" },
      { name: "origin/main", kind: "remote", age: 1800, subject: "fix(api): retry idempotent writes on 503" },
      { name: "feat/onboarding-checklist", kind: "local", age: 240, subject: "wip: checklist steps" },
      { name: "feat/onboarding-checklist-a", kind: "local", age: 300, subject: "try: steps as a wizard" },
      { name: "fix/cache-stampede", kind: "local", age: 2400, subject: "fix(cache): single-flight on miss" },
      { name: "feat/billing-v2", kind: "local", age: 9000, subject: "feat(billing): proration preview" },
      { name: "chore/bump-vite", kind: "local", age: 93_600, subject: "chore: vite 8" },
      { name: "release/2.14", kind: "local", age: 259_200, subject: "release: 2.14.3" },
      { name: "exp/streaming-ssr", kind: "local", age: 518_400, subject: "exp: stream the shell first" },
      { name: "origin/feat/ledger-export", kind: "remote", age: 7200, subject: "feat(ledger): CSV export" },
      { name: "origin/fix/flaky-e2e-login", kind: "remote", age: 14_400, subject: "test: wait for the session cookie" },
      { name: "origin/feat/audit-log-filters", kind: "remote", age: 30_000, subject: "feat(audit): filter by actor" },
      { name: "origin/chore/drop-node-20", kind: "remote", age: 86_000, subject: "chore: require node 22" },
      {
        name: "origin/perf/query-planner-hints",
        kind: "remote",
        age: 172_000,
        subject: "perf: hint the planner on hot paths",
      },
      { name: "origin/release/2.14", kind: "remote", age: 259_200, subject: "release: 2.14.3" },
      { name: "v2.14.3", kind: "tag", age: 259_200, subject: "release: 2.14.3" },
      { name: "v2.14.2", kind: "tag", age: 900_000, subject: "release: 2.14.2" },
    ],
  });
  repos.set("/Users/ada/src/clove", {
    status: {
      name: "clove",
      root: "/Users/ada/src/clove",
      id: "clove-91c2d7e4",
      state: "/Users/ada/.clove/repos/clove-91c2d7e4",
      clone_root: "/Users/ada/src/clove.clove",
      base: "origin/main",
      backend: "asif",
      golden: golden({
        generation: 3,
        commit: "3795a72c1d0e9f8a7b6c5d4e3f2a1b0c9d8e7f6a",
        age_secs: 50 * 60,
        behind: 0,
        image_bytes: 1.1 * GB,
        steps: ["cargo"],
        timings: [
          { step: "fetch", ms: 610 },
          { step: "clone golden", ms: 22 },
          { step: "mount", ms: 350 },
          { step: "checkout", ms: 420 },
          { step: "warm cargo", ms: 48_200 },
          { step: "index", ms: 90 },
          { step: "unmount", ms: 380 },
        ],
      }),
      steps: [cargo],
      steps_detected: true,
    },
    clones: [
      clone("clove", {
        name: "desktop",
        own_bytes: 310 * MB,
        branch: "desktop",
        dirty: true,
        ahead: 3,
        image_bytes: 820 * MB,
        age: 40 * 60,
        golden_generation: 3,
      }),
      clone("clove", {
        name: "tui-polish",
        own_bytes: 45 * MB,
        branch: "tui-polish",
        ahead: 1,
        image_bytes: 140 * MB,
        age: 5 * 3600,
        golden_generation: 3,
      }),
    ],
    gc: [],
    prs: [],
    worktrees: [],
    stale: null,
    layers: ["team"],
    refs: [
      { name: "main", kind: "local", age: 3000, subject: "feat: clove core and CLI" },
      { name: "desktop", kind: "local", age: 2400, subject: "feat(desktop): tray popover" },
      { name: "tui-polish", kind: "local", age: 18_000, subject: "tui: keep selection on refresh" },
      { name: "origin/main", kind: "remote", age: 3000, subject: "feat: clove core and CLI" },
    ],
  });
  repos.set("/Users/ada/src/site", {
    status: {
      name: "site",
      root: "/Users/ada/src/site",
      id: "site-0b7e55a1",
      state: "/Users/ada/.clove/repos/site-0b7e55a1",
      clone_root: "/Users/ada/src/site.clove",
      base: "origin/main",
      backend: "asif",
      golden: golden({
        generation: 1,
        commit: "b2c3d4e5f60718293a4b5c6d7e8f90a1b2c3d4e5",
        age_secs: 9 * 86_400,
        behind: 2,
        image_bytes: 740 * MB,
        steps: ["pnpm"],
        timings: [
          { step: "create image", ms: 820 },
          { step: "mount", ms: 330 },
          { step: "fetch", ms: 900 },
          { step: "checkout", ms: 1300 },
          { step: "warm pnpm", ms: 31_400 },
          { step: "index", ms: 120 },
          { step: "unmount", ms: 290 },
        ],
      }),
      steps: [pnpm],
      steps_detected: true,
    },
    clones: [],
    gc: [],
    prs: [],
    worktrees: [],
    stale: null,
    layers: [],
    refs: [
      { name: "main", kind: "local", age: 800_000, subject: "content: pricing page copy" },
      { name: "origin/main", kind: "remote", age: 80_000, subject: "fix: og image size" },
    ],
  });
  if (PR_CASES) addPrCases(repos.get("/Users/ada/src/clove"));
  if (BG_INIT) repos.set(BG_INIT_ROOT, unbuilt());
  return repos;
}

/** `?bginit=1`: an `api` repo with no golden image yet, which `clove init` builds from a terminal. */
const BG_INIT = !!new URLSearchParams(globalThis.location?.search).get("bginit");
export const BG_INIT_ROOT = "/Users/ada/src/api";

function unbuilt(): MockRepo {
  return {
    status: {
      name: "api",
      root: BG_INIT_ROOT,
      id: "api-7c2f9e10",
      state: "/Users/ada/.clove/repos/api-7c2f9e10",
      clone_root: `${BG_INIT_ROOT}.clove`,
      base: "origin/main",
      backend: "asif",
      golden: null,
      steps: [pnpm],
      steps_detected: true,
    },
    clones: [],
    gc: [],
    prs: [],
    worktrees: [],
    stale: null,
    layers: [],
    refs: [{ name: "origin/main", kind: "remote", age: 900, subject: "feat: rate limits per key" }],
  };
}

/** `?prcases=1`: the clove repo gets a clone per PR state and attention reason, to see their marks on the map. */
const PR_CASES = !!new URLSearchParams(globalThis.location?.search).get("prcases");

function addPrCases(r: MockRepo | undefined) {
  if (!r) return;
  const why = (reasons: AttentionReason[], summary: string) => ({ reasons, summary });
  const cases: [string, "open" | "merged" | "closed", Pr["attention"], Partial<CloneInfo>?][] = [
    ["pr-open", "open", null],
    ["pr-open-modified", "open", null, { dirty: true, ahead: 3, behind: 12 }],
    ["pr-open-behind", "open", null, { ahead: 2, behind: 40 }],
    ["pr-open-forked", "open", null, { forked_from: "pr-open" }],
    [
      "pr-checks-failing",
      "open",
      why([{ kind: "checks_failing", jobs: ["rust-linux", "macos"] }], "CI failing in rust-linux, macos"),
    ],
    ["pr-changes-requested", "open", why([{ kind: "changes_requested" }], "review requests changes")],
    ["pr-unresolved-threads", "open", why([{ kind: "unresolved_threads", count: 3 }], "3 unresolved threads")],
    ["pr-conflicts", "open", why([{ kind: "conflicts" }], "conflicts with main")],
    [
      "pr-everything",
      "open",
      why(
        [
          { kind: "checks_failing", jobs: ["rust-linux"] },
          { kind: "changes_requested" },
          { kind: "unresolved_threads", count: 2 },
          { kind: "conflicts" },
        ],
        "CI failing in rust-linux; review requests changes; 2 unresolved threads; conflicts with main",
      ),
    ],
    ["pr-merged", "merged", null],
    ["pr-merged-modified", "merged", null, { dirty: true }],
    ["pr-merged-old-image", "merged", null, { golden_generation: 1 }],
    ["pr-closed", "closed", null],
  ];
  cases.forEach(([name, state, attention, extra], i) => {
    r.clones.push(
      clone("clove", {
        name,
        own_bytes: 20 * MB,
        branch: name,
        ahead: 1,
        age: (i + 1) * 600,
        golden_generation: 3,
        ...extra,
      }),
    );
    r.prs.push(
      check(
        name,
        name,
        state === "merged" ? "prune" : "keep",
        `PR #${200 + i} ${state}`,
        { number: 200 + i, state, attention },
        20,
      ),
    );
  });
}

export const machineChecks: Check[] = [
  { name: "disk images", level: "ok", detail: "ASIF via diskutil (macOS 26+)", fix: null },
  { name: "state volume", level: "ok", detail: "/Users/ada/.clove is on APFS", fix: null },
  { name: "git", level: "ok", detail: "2.51.0", fix: null },
];

export const PNPM_OUTPUT = [
  "Lockfile is up to date, resolution step is skipped",
  "Progress: resolved 1832, reused 1829, downloaded 3, added 0",
  "Packages: +3 -1",
  "Progress: resolved 1832, reused 1829, downloaded 3, added 3, done",
  "dependencies:",
  "+ vite 8.3.8 (8.3.7 is installed)",
  "Done in 2.1s using pnpm v10.11.0",
];

export const CARGO_OUTPUT = [
  "   Compiling proc-macro2 v1.0.101",
  "   Compiling serde v1.0.228",
  "   Compiling tokio v1.48.0",
  "   Compiling api-core v0.1.0 (/Users/ada/src/mono/crates/api-core)",
  "   Compiling api v0.1.0 (/Users/ada/src/mono/crates/api)",
  "    Finished `dev` profile [unoptimized + debuginfo] target(s) in 41.20s",
];

/** Checkpoints per clone, oldest first: `${root}\0${name}`. */
export function seedCheckpoints(): Map<string, Checkpoint[]> {
  const cp = (clone: string, id: string, age: number, head: string, own: number, auto = false): Checkpoint => ({
    id,
    clone,
    created_at: now() - age,
    created_ms: 0,
    head,
    branch: "feat/onboarding-checklist",
    auto,
    took_ms: 46,
    own_bytes: own,
  });
  const name = "feat-onboarding-checklist";
  return new Map([
    [
      `/Users/ada/src/mono\0${name}`,
      [cp(name, "green-tests", 40 * 60, "c0ffee12ab34", 21 * MB), cp(name, "cp-2", 9 * 60, "8f3c2a1e9b7d", 2 * MB)],
    ],
  ]);
}
