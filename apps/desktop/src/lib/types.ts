// Mirrors the serde shapes of clove-core and the desktop commands.

export type Timing = { step: string; ms: number };

/** A known repo before git is asked anything: see `repo_list`. */
export type RepoRef = Pick<RepoSummary, "id" | "name" | "root">;

export type RepoSummary = {
  id: string;
  name: string;
  root: string;
  clones: number;
  mounted: number;
  generation: number | null;
  behind: number | null;
  /** A new clone would rerun a step, or past the age/commit safety net. */
  stale: boolean;
  refreshing: boolean;
  /** Clones the last PR check found merged and clean. */
  prunable: number;
  error: string | null;
};

export type Step = {
  name: string;
  warm?: string | null;
  setup?: string | null;
  watch: string[];
  wrap: boolean;
  env: Record<string, string>;
  tool?: string | null;
};

export type GoldenStatus = {
  generation: number;
  commit: string;
  base: string;
  created_at: number;
  timings: Timing[];
  steps: string[];
  dirty: boolean;
  age_secs: number;
  behind: number | null;
  image_bytes: number;
};

export type RepoStatus = {
  name: string;
  root: string;
  id: string;
  state: string;
  clone_root: string;
  base: string;
  backend: "asif" | "sparse" | null;
  golden: GoldenStatus | null;
  clones: number;
  mounted: number;
  steps: Step[];
  steps_detected: boolean;
};

export type CloneInfo = {
  name: string;
  path: string;
  mounted: boolean;
  branch: string | null;
  head: string | null;
  dirty: boolean | null;
  ahead: number | null;
  behind: number | null;
  /** Allocated image size, mostly blocks shared with the golden image. */
  image_bytes: number;
  /** Bytes this clone does not share: what removing it frees. Missing in old mocks. */
  own_bytes?: number;
  /** Wall-clock time of `clove new`. */
  total_ms?: number;
  created_at: number;
  golden_generation: number;
  timings: Timing[];
  failed_steps: string[];
  /** Broken outside clove (worktree deleted, unregistered); cleanup removes it. */
  issue?: string;
  /** Removal asked while in use; it goes once nothing uses it. */
  removing_when_free?: boolean;
  /** A `clove update` (or a rebase or merge) stopped on conflicts. */
  operation?: "rebase" | "merge";
  /** dirty/ahead/behind are the last known values while git is asked again. */
  status_pending?: boolean;
  /** The clone this one was forked from (`clove fork`). */
  forked_from?: string;
  /** How many checkpoints it has, `before-rewind` included. Missing in old mocks. */
  checkpoints?: number;
};

/** A process using a clone (`clove_core::CloneProcess`). */
export type CloneProcess = {
  pid: number;
  ppid: number;
  /** Program name: `zsh`, `node`, `claude`. */
  command: string;
  /** What it is in words: `git fsmonitor`, else the command. */
  label: string;
  /** Command line, home as `~`; empty for another user's process. */
  args: string;
  /** The app it runs under: `Ghostty`, `Visual Studio Code`, `Rex`. Null: none (a daemon). */
  app: string | null;
  /** A tool between it and the app: `claude`, `tmux`, `ssh`. */
  via: string | null;
  /** TCP ports it listens on. */
  ports: number[];
  age_secs: number | null;
  /** Why clove won't stop it (clove itself, another user's); null: it may. */
  keep: string | null;
  /** A helper clove stops itself before unmount, remove or rename (git fsmonitor, an orphan daemon): not "in use". */
  helper: boolean;
};

/** Processes by clone name; an unmounted clone has none. */
export type CloneProcesses = Record<string, CloneProcess[]>;

/** What stopping processes did (`clove_core::Stopped`). */
export type Stopped = {
  stopped: number[];
  /** Still running after 3s (only without kill). */
  running: number[];
  refused: { pid: number; reason: string }[];
  /** Clones that waited for these to exit, removed now. */
  removed: string[];
};

/** An agent clove reads sessions from (`clove_core::sessions::sources`). */
export type SessionSourceInfo = {
  id: string;
  label: string;
  /** One character the TUI shows; the app maps `id` to an icon. */
  glyph: string;
  installed: boolean;
  can_read: boolean;
  can_resume: boolean;
};

/** A running agent process holding a session. */
export type LiveSession = { pid: number; status: string | null };

/** An agent session (`clove_core::sessions::Session`). */
export type AgentSession = {
  source: string;
  source_label: string;
  id: string;
  /** `subagent` or `subagent:<type>`; null: a session of its own. */
  kind: string | null;
  parent: string | null;
  /** Its title, a subagent's description, or its first prompt. */
  title: string;
  description: string | null;
  parent_title: string | null;
  cwd: string | null;
  log: string;
  first_at: number;
  last_at: number;
  prompts: number;
  can_read: boolean;
  can_resume: boolean;
  live: LiveSession | null;
};

/** How sure a session-to-clone link is, strongest first. */
export type Strength = "made" | "strong" | "medium" | "weak";

/** A session linked to a clone (`clove_core::sessions::Link`). */
export type SessionLink = AgentSession & { strength: Strength; why: string };

/** Linked sessions by clone name, strongest and latest first. */
export type CloneSessions = Record<string, SessionLink[]>;

/** How a tool call's input can be drawn (`conv::ToolView`). */
export type ToolView =
  | { view: "edit"; path: string; old: string; new: string }
  | { view: "write"; path: string; content: string }
  | { view: "patch"; text: string }
  | { view: "shell"; command: string }
  | { view: "todos"; items: { text: string; status: string }[] };

/** One thing in a conversation (`conv::Item`). */
export type ConvItem =
  | { kind: "user"; text: string; at: number }
  | { kind: "assistant"; text: string; at: number }
  | { kind: "thinking"; text: string; at: number }
  | { kind: "note"; text: string; at: number }
  | {
      kind: "tool";
      id: string;
      name: string;
      input: string;
      detail: string;
      result: string | null;
      result_lines: number;
      error: boolean;
      agent: string | null;
      view?: ToolView;
      at: number;
    };

/** A page of a conversation: lines `start..end` of `total`. */
export type ConversationPage = {
  session: AgentSession;
  items: ConvItem[];
  start: number;
  end: number;
  total: number;
};

/** Lines appended to a watched conversation, from `start` (`conversation-appended`). */
export type ConversationAppended = {
  id: string;
  items: ConvItem[];
  start: number;
  end: number;
  total: number;
};

/** A frozen copy of a clone (`clove_core::CheckpointInfo`). */
export type Checkpoint = {
  id: string;
  clone: string;
  created_at: number;
  created_ms: number;
  head: string | null;
  branch: string | null;
  /** Made by a rewind (`before-rewind`), not asked for. */
  auto: boolean;
  took_ms: number;
  /** Disk only this checkpoint holds: what dropping it frees. */
  own_bytes: number;
};

/** What a rewind did (`clove_core::Rewound`). */
export type Rewound = {
  clone: string;
  to: string;
  saved: string | null;
  branch_moved: [string, string] | null;
  timings: Timing[];
  total_ms: number;
};

/** What a rename did (`clove_core::Renamed`). */
export type Renamed = {
  from: string;
  old_path: string;
  /** The branch before the rename. */
  old_branch: string | null;
  branch_renamed: boolean;
  /** Why the branch kept its name, when that wasn't asked for. */
  branch_note: string | null;
  clone: CloneInfo;
};

/** A plain git worktree clove didn't make (clove_core::OtherWorktree). */
export type OtherWorktree = {
  name: string;
  path: string;
  branch: string | null;
  head: string | null;
  locked: boolean;
  lock_reason: string | null;
  /** git's reason when it would prune the registration (folder gone). */
  prunable: string | null;
  missing: boolean;
  dirty: boolean | null;
  /** Detached only: commits on no branch, which removing it would orphan. */
  detached_commits: number | null;
  pr: Pr | null;
  /** Why clove won't remove or adopt it. */
  blocker: string | null;
  /** `git status --short` lines when dirty (at most a dozen) and their total. */
  changes?: string[];
  changes_total?: number;
  /** Only a lock and/or uncommitted changes block it: both can be overridden. */
  can_force?: boolean;
  /** Why it can't become a clone; uncommitted changes don't stop it (they move). */
  adopt_blocker?: string | null;
};

export type CheckLevel = "ok" | "warn" | "fail";
export type Check = { name: string; level: CheckLevel; detail: string; fix: string | null };

export type GitRef = { name: string; kind: "local" | "remote" | "tag"; date: number; subject: string };
export type Refs = { base: string; refs: GitRef[] };

/** A git repo clove doesn't manage yet (`clove repos --candidates`). */
export type RepoCandidate = { root: string; name: string; branch: string | null; active: number };

export type PreviewStep = { name: string; warm: string | null; setup: string | null; tool: string | null };

/** What `clove init` would do for a repo, computed without changing anything. */
export type InitPreview = {
  root: string;
  name: string;
  initialized: boolean;
  base: string;
  base_found: boolean;
  steps: PreviewStep[];
  steps_detected: boolean;
  nested_skipped: string[];
  copy: string[];
  exec: "auto" | "direnv" | "mise" | "none";
  image_size: string;
  clone_root: string;
  state: string;
  missing_tools: string[];
  machine: Check[];
};

export type Discovered = {
  root: string;
  name: string;
  initialized: boolean;
  base: string;
  steps: string[];
};

export type AppId =
  | "terminal"
  | "ghostty"
  | "iterm"
  | "warp"
  | "kitty"
  | "alacritty"
  | "wezterm"
  | "vscode"
  | "cursor"
  | "zed"
  | "finder";

export type OpRequest =
  | { kind: "init"; root: string }
  | { kind: "refresh"; root: string }
  | {
      kind: "new";
      root: string;
      branch?: string | null;
      base?: string | null;
      name?: string | null;
      no_setup?: boolean;
      detach?: boolean;
    }
  | { kind: "remove"; root: string; name: string; force?: boolean; delete_branch?: boolean }
  | { kind: "remove_worktree"; root: string; path: string; delete_branch?: boolean; force?: boolean; unlock?: boolean }
  | { kind: "adopt"; root: string; path: string; name?: string | null }
  | { kind: "deinit"; root: string }
  | { kind: "fork"; root: string; from: string; name?: string | null }
  | { kind: "rewind"; root: string; name: string; id?: string | null; force?: boolean }
  | { kind: "update"; root: string; name: string; step?: "run" | "continue" | "abort"; autostash?: boolean };

/** What `clove update` did (clove_core::update::Update). */
export type UpdateResult =
  | { result: "up_to_date"; base: string }
  | {
      result: "updated";
      base: string;
      strategy: "rebase" | "merge";
      commits: number | null;
      hint: string | null;
      failed_steps: string[];
    }
  | { result: "conflict"; base: string; strategy: "rebase" | "merge"; files: string[] };

export type CloveEvent =
  | { event: "start"; step: string }
  | { event: "done"; step: string; took: number }
  | { event: "skip"; step: string; reason: string }
  | { event: "output"; step: string; line: string }
  | { event: "warn"; message: string }
  | { event: "info"; message: string };

export type OpStarted = { id: string; at: number; op: OpRequest };
export type OpEvent = { id: string; at: number; event: CloveEvent };
/** A refusal the UI acts on: a busy volume (rewind), a clone in use (rename). */
export type ErrorKind = "busy" | "in_use";
/** A failed command or op (clove-desktop's `CmdError`). `users`: who holds the clone. */
export type CmdError = { kind: ErrorKind | null; message: string; users?: string[] };
export type OpFinished = { id: string; at: number; ok: boolean; error: CmdError | null; result: unknown };

export type Freshness = {
  age_secs: number;
  behind: number | null;
  stale: boolean;
  changed_steps: string[];
  reason: string | null;
  refreshing: number | null;
};

export type Config = {
  base: string;
  clone_root: string;
  image_size: string;
  fetch: boolean;
  fetch_interval: number;
  spare: boolean;
  exec: "auto" | "direnv" | "mise" | "none";
  env: Record<string, string>;
  steps: Step[];
  steps_detected: boolean;
  /** Configured copy pathspecs, or null when env-like ignored files are detected. */
  copy: string[] | null;
  refresh: { auto: boolean; max_age_secs: number; max_behind: number };
  prune: { auto: boolean };
  /** resolver: the command offered on conflicts; null when off. */
  update: { strategy: "rebase" | "merge"; resolver: string | null };
  sources: string[];
};

export type ConfigLayer = { label: string; path: string; exists: boolean };

export type RepoConfig = {
  config: Config;
  layers: ConfigLayer[];
  copy: string[];
  freshness: Freshness | null;
  state_home: string;
  fields: FieldState[];
};

/** A config file, lowest precedence first: all repos, team, you for this repo. */
export type Layer = "all" | "team" | "you";
export const LAYERS: Layer[] = ["all", "team", "you"];

/** clove_core::config::Kind: how a setting is edited. */
export type FieldKind =
  | { type: "text" | "bool" | "seconds" | "duration" | "int" | "size" | "list" | "map" }
  | { type: "choice"; options: string[] };

/** clove_core::settings::FieldState: one setting across the config files. */
export type FieldState = {
  key: string;
  label: string;
  section: string;
  kind: FieldKind;
  help: string;
  default: { value: string } | "resolved";
  /** Per layer, in LAYERS order; null where that file doesn't set it. */
  layers: (string | null)[];
  effective: string;
  /** null: the default applies. */
  source: Layer | null;
};

export type PrState = "open" | "merged" | "closed";
/** Why an open PR needs attention (clove-core attention::Reason). */
export type AttentionReason =
  | { kind: "checks_failing"; jobs: string[] }
  | { kind: "changes_requested" }
  | { kind: "unresolved_threads"; count: number }
  | { kind: "conflicts" };
export type Attention = { reasons: AttentionReason[]; summary: string };
export type Pr = {
  number: number;
  state: PrState;
  head_oid: string;
  title: string;
  url: string;
  /** Open PRs only, and only when something needs attention. */
  attention?: Attention | null;
};
export type Verdict = "prune" | "review" | "keep";
export type MergeCheck = {
  clone: string;
  branch: string | null;
  head: string | null;
  pr: Pr | null;
  verdict: Verdict;
  reason: string;
  own_bytes: number;
};

export type WorktreeCheck = {
  name: string;
  path: string;
  branch: string | null;
  head: string | null;
  pr: Pr | null;
  verdict: Verdict;
  reason: string;
};

export type Cleanup = {
  leftovers: string[];
  checks: MergeCheck[];
  worktrees: WorktreeCheck[];
  warning: string | null;
  removed: string[];
  removed_worktrees: string[];
  kept: string[];
};

/** Whether coding agents know clove (`clove agents`); null when none is installed. */
export type AgentsState = "installed" | "outdated" | "missing" | null;

export type AgentsSetResult = {
  state: AgentsState;
  opencode_skipped: boolean;
  skipped_foreign: number;
};

/** One removal from `clove log`. */
export type Removed = {
  repo: string;
  root: string;
  at: number;
  kind: "clone" | "worktree";
  name: string;
  path: string;
  branch: string | null;
  head: string | null;
  by: "hand" | "prune" | "auto-prune" | "claude-hook" | "opencode-hook";
  reason: string | null;
  branch_deleted: boolean;
  /** The command that brings the branch back, when it was deleted. */
  restore: string | null;
};

export type ShellStatus = {
  shell: "zsh" | "bash" | "fish" | null;
  installed: boolean;
  rc: string | null;
  line: string | null;
};

/** A clone's changes against the merge-base with its base (`clove_core::CloneDiff`). */
export type CloneDiff = {
  base: string;
  merge_base: string;
  patch: string;
  truncated: boolean;
  skipped: string[];
  attrs: FileAttrs[];
  /** Innermost first: a file belongs to the longest `dir` prefix. */
  packages: Package[];
};

/** A directory with a package manifest; `dir` is "" for the repo root. */
export type Package = { dir: string; name: string; manifest: string };

/** What `.gitattributes` says about a changed file, when it matters for display. */
export type FileAttrs = {
  path: string;
  /** `binary` or `-diff`. */
  binary: boolean;
  /** `linguist-generated` or `linguist-vendored`. */
  generated: boolean;
  /** A `filter` (LFS) or a `diff=<driver>` textconv: no whole-file context. */
  converted: boolean;
};

/** One `clove new`, as it went (`clove_core::stats::Created`). */
export type Created = {
  at: number;
  name: string;
  branch: string | null;
  base: string;
  golden_generation: number;
  total_ms: number;
  timings: Timing[];
  failed_steps: string[];
};

export type StepStat = { step: string; runs: number; median_ms: number; p90_ms: number; max_ms: number };

/** How fast clones come in one repo (`clove_core::stats::Stats`). */
export type Stats = {
  clones: number;
  median_ms: number;
  p90_ms: number;
  fastest_ms: number;
  slowest_ms: number;
  fast: number;
  reran: number;
  clean_median_ms: number | null;
  steps: StepStat[];
  golden_builds: number;
  golden_median_ms: number | null;
};

export type GoldenBuild = {
  at: number;
  generation: number;
  commit: string;
  base: string;
  total_ms: number;
  timings: Timing[];
};

export type RepoStats = { repo: string; root: string; stats: Stats; created: Created[]; golden_builds: GoldenBuild[] };

export type InstallSource = "brew" | "manual";

/** A GitHub release (`clove_core::upgrade::Release`). */
export type Release = { version: string; url: string; notes: string; published_at: string | null };

/** What the CLI side of an update did (`upgrade::Upgraded`). */
export type Upgraded = {
  from: string;
  to: string | null;
  app: boolean;
  /** The release whose app isn't in the tap yet: the app stays as is. */
  app_pending?: string;
  /** A newer app in the tap: the app quits to install it. */
  app_ready?: string;
};

/** Where clove stands against its latest release (`upgrade::UpgradeState`). */
export type UpgradeState = {
  /** The running app's version. */
  current: string;
  latest: Release | null;
  available: boolean;
  checked_at: number;
  /** Why the last check failed. */
  error: string | null;
  /** Why the last upgrade failed (shown once after the app reopens). */
  upgrade_error: string | null;
  cli: InstallSource;
  cli_path: string | null;
  cli_version: string | null;
  app_source: InstallSource;
  /** A newer app is installed on disk than the one running. */
  restart_to: string | null;
};
