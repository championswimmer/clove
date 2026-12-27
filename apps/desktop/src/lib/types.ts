// Mirrors the serde shapes of clove-core and the desktop commands.

export type Timing = { step: string; ms: number };

/** An image the repo tracks that could be its mark: see `repo_icons`. */
export type IconCandidate = { path: string; bytes: number };
export type IconData = { mime: string; base64: string };

/** A known repo before git is asked anything: see `repo_list`. */
export type RepoRef = Pick<RepoSummary, "id" | "name" | "root" | "group">;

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
  /** Its repo group (`set_repo_layout`); absent from a clove older than repo groups. */
  group?: string | null;
};

export type Step = {
  name: string;
  warm?: string | null;
  setup?: string | null;
  /** Runs in a clone before it is removed. */
  teardown?: string | null;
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
  /** Detected nested projects whose warm failed: the image was built without them. */
  failed_steps: string[];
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
  /** Linux: clone_root names a folder other than where the volume mounted (clove_core::live_in). */
  live_in_drift?: LiveInDrift | null;
  base: string;
  backend: "asif" | "sparse" | null;
  golden: GoldenStatus | null;
  clones: number;
  mounted: number;
  steps: Step[];
  steps_detected: boolean;
  trash?: TrashSummary;
  freshness?: Freshness | null;
  /** A golden build running now, by the app or another process (the service). Absent from older remotes. */
  refresh?: RefreshProgress | null;
};

/** `clove_core::RefreshProgress`: who builds the golden image and which step it is on. */
export type RefreshProgress = {
  /** 0: an older clove that didn't say. */
  pid: number;
  /** Like `clove refresh --all-repos --if-stale`. */
  command: string;
  since: number | null;
  step: string | null;
  step_since: number | null;
  /** Asked to stop, not stopped yet. */
  cancelling: boolean;
  /** Every step it plans, in build order, and how far each got. Absent or empty from an older clove. */
  steps?: RefreshStep[];
};

/** `clove_core::RefreshStepState`. */
export type RefreshStepState = "pending" | "running" | "done" | "unchanged" | "skipped" | "failed" | "cancelled";

/** `clove_core::RefreshStep`: one step of a golden build. */
export type RefreshStep = {
  name: string;
  state: RefreshStepState;
  /** Unix seconds it started. */
  started_at: number | null;
  /** How long it took (done, failed, cancelled). */
  ms: number | null;
  /** Unchanged: the generation whose output the image keeps. */
  since_gen: number | null;
  /** Skipped or failed: why, in one line. */
  detail: string | null;
};

/** `clove_core::TrashSummary`: what the repo's trash holds. */
export type TrashSummary = {
  entries: number;
  bytes: number;
  /** 0: removals delete at once. */
  keep_secs: number;
  disk_low: boolean;
  /** Free space the trash gives way to keep (`trash.min_free`); 0: never. */
  min_free_bytes: number;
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
  /** Bytes this clone does not share: what removing it frees, as last measured. Missing until measured. */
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
  /** `CLOVE_PORT_OFFSET`: missing until the clone first gets its slot. */
  port_offset?: number;
  /** `CLOVE_ID`: kept across renames and the trash; missing until first made. */
  id?: string;
  /** The group it is filed under (`clove group`); forks inherit it. */
  group?: string;
  /** Made with `clove new --path`: `path` is the folder the tool that made it chose. */
  placed?: boolean;
};

/** A colour name from the machines' palette (`MACHINE_COLORS`). */
export type GroupColor = "bottle" | "sage" | "teal" | "blue" | "plum" | "red" | "amber" | "slate";

/** A group of clones (`clove_core::groups::Group`). */
export type CloneGroup = { name: string; color: GroupColor; clones: string[] };

/** Ungrouped clones whose branches share a word: offered, never applied. */
export type GroupSuggestion = { name: string; clones: string[]; existing: boolean };

/** `clove groups`. */
export type Groups = { groups: CloneGroup[]; suggestions: GroupSuggestion[] };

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

/** One `clove suggest` suggestion: a step, and why (`suggest::Suggestion`). */
export type SetupSuggestion = {
  name: string;
  kind: "install" | "codegen" | "build";
  /** Where it runs in the worktree ("" for its root). */
  dir: string;
  step: Partial<Step> & { name: string };
  /** The step as an `[[add_step]]` table. */
  toml: string;
  confidence: "low" | "medium" | "high";
  score: number;
  /** team: fits `.clove.toml`; you: names this machine's paths. */
  scope: "team" | "you";
  evidence: {
    clones: string[];
    sessions: { source: string; id: string }[];
    runs: number;
    early: number;
    fixes: number;
    confirmed: number;
    commands: { text: string; count: number }[];
    errors: { text: string; count: number }[];
  };
};

export type SetupSuggestions = {
  repo: string;
  sessions: number;
  clones: number;
  suggestions: SetupSuggestion[];
  /** Commands agents ran that a step already runs. */
  covered: { step: string; dir: string; command: string; clones: number }[];
  /** Some logs had more to read than one call reads; the next goes on. */
  partial: boolean;
};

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
      /** The folder it ran in, when the log says. */
      cwd?: string;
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

/** What `clove close` did (`clove_core::Closed`). */
export type Closed = {
  clone: string;
  pr: { action: "close" | "already_merged" | "already_closed" | "no_pr"; number?: number; url?: string };
  remote: { action: "delete" | "keep_moved" | "keep" | "absent"; remote?: string; branch?: string; tip?: string };
  trashed: boolean;
  when_free: string[];
  remote_deleted: boolean;
  /** One line per thing done or left alone. */
  done: string[];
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
  /** Where the old branch was pushed, when it was renamed anyway: that remote branch keeps the old name. */
  pushed?: string;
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

/** Linux: clones live somewhere other than clone_root says (clove_core::live_in::LiveInDrift). */
export type LiveInDrift = {
  configured: string;
  actual: string;
  fix: string;
  /** Where /etc/fstab mounts the repo's image; null without a line. */
  fstab_at?: string | null;
};

/** Linux: the /etc/fstab line a repo needs for clones to live in clone_root (clove_core::fstab::FstabPlan). */
export type FstabPlan = { line: string; folder: string; command: string };

/** What adding that line through pkexec did; `not_added` carries the command to run in a terminal. */
export type FstabOutcome =
  | { outcome: "added" }
  | { outcome: "already_there" }
  | { outcome: "not_added"; why: string; command: string };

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
  nested_notes: NestedNote[];
  copy: string[];
  exec: "auto" | "direnv" | "mise" | "none";
  image_size: string;
  clone_root: string;
  state: string;
  missing_tools: string[];
  machine: Check[];
  /** Linux: the /etc/fstab line clones need to live in clone_root; null when there is one, and on macOS. */
  fstab?: FstabPlan | null;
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
  | "rex"
  | "kitty"
  | "alacritty"
  | "wezterm"
  | "vscode"
  | "vscode-insiders"
  | "cursor"
  | "windsurf"
  | "vscodium"
  | "zed"
  | "sublime"
  | "xcode"
  | "intellij"
  | "goland"
  | "webstorm"
  | "pycharm"
  | "rustrover"
  | "clion"
  | "phpstorm"
  | "rubymine"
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
      group?: string | null;
    }
  | {
      kind: "remove";
      root: string;
      name: string;
      force?: boolean;
      delete_branch?: boolean;
      no_teardown?: boolean;
      /** Something holds it: unmount it anyway, as cleanup removes it. */
      force_unmount?: boolean;
    }
  | { kind: "close"; root: string; name: string; force?: boolean; keep_remote?: boolean; comment?: string | null }
  | { kind: "remove_worktree"; root: string; path: string; delete_branch?: boolean; force?: boolean; unlock?: boolean }
  | { kind: "adopt"; root: string; path: string; name?: string | null }
  /** `all`: `clove deinit --all`, every clone and the trash first; `force` even with work that would be lost. */
  | { kind: "deinit"; root: string; all?: boolean; force?: boolean }
  /** Linux: clones drifted from clone_root; removes them and the golden image, then builds it again there. */
  | { kind: "move_live_in"; root: string }
  | { kind: "fork"; root: string; from: string; name?: string | null }
  | { kind: "rewind"; root: string; name: string; id?: string | null; force?: boolean }
  | { kind: "update"; root: string; name: string; step?: "run" | "continue" | "abort"; autostash?: boolean };

/** A clone as "Remove from clove" finds it (clove_core::DeinitClone). */
export type DeinitClone = {
  name: string;
  branch: string | null;
  /** Null when git couldn't say. */
  dirty: boolean | null;
  /** Commits on no remote and not in the base; null when git couldn't say. */
  unpushed: number | null;
  users: string[];
};

/** What `clove deinit --all` would remove (clove_core::DeinitPlan). */
export type DeinitPlan = {
  repo: string;
  root: string;
  /** Forks before their parents. */
  clones: DeinitClone[];
  trash: number;
  /** All of the repo's clove state, freed. */
  bytes: number;
};

/** What `clove deinit --all` did (clove_core::DeinitAll). */
export type DeinitAll = { deinit: string; removed: string[]; trash_emptied: number; freed_bytes: number };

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
export type ErrorKind = "busy" | "in_use" | "cancelled" | "dirty";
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
  /** A refresh was cancelled at the base's current commit: auto refresh waits for it to move. */
  cancelled_at?: number | null;
};

/** What detection left out (nested projects, a direnv step), and why. `warn`: they get nothing warmed. */
export type NestedNote = { warn: boolean; what: string; dirs: string[] };

/** Where a step comes from: an add_step named like an earlier step overrides it in place. */
export type StepOrigin = "detected" | "configured" | "added" | "overrides";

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
  /** Per step, in the same order. */
  step_origins: StepOrigin[];
  /** Added steps that install a detected project under another name: both run. */
  step_overlaps: { step: string; detected: string; dir: string }[];
  steps_detected: boolean;
  nested_installs: number;
  nested: { notes: NestedNote[] };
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
  | { type: "text" | "bool" | "seconds" | "duration" | "int" | "size" | "min_free" | "list" | "map" }
  | { type: "choice"; options: string[] };

/** clove_core::settings::FieldState: one setting across the config files. */
export type FieldState = {
  key: string;
  label: string;
  section: string;
  kind: FieldKind;
  help: string;
  default: { value: string } | "resolved";
  /** Only your own files set it: clove ignores it in the team file. */
  personal?: boolean;
  /** Per layer, in LAYERS order; null where that file doesn't set it. */
  layers: (string | null)[];
  effective: string;
  /** null: the default applies. */
  source: Layer | null;
  /** What the value doesn't do as one would expect, e.g. clones living elsewhere. */
  note?: string | null;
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
  /** Merged and clean, but younger than prune.min_age: kept until this unix time. */
  held_until?: number;
  /** Missing until the clone's size is measured. */
  own_bytes?: number;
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
  /** When GitHub was asked (unix seconds). */
  checked_at: number | null;
  leftovers: string[];
  checks: MergeCheck[];
  worktrees: WorktreeCheck[];
  warning: string | null;
  removed: string[];
  removed_worktrees: string[];
  kept: string[];
  /** Clones something holds: marked to go once free, or kept by this cleanup. */
  busy: BusyClone[];
  /** Local branches no worktree has checked out; empty after an apply, which never deletes them. */
  branches: BranchCheck[];
};

/** How sure cleanup is that a branch's change is in the base (clove_core::Grade). */
export type BranchGrade = "exact" | "likely" | "empty";

/** A local branch outside every worktree, judged on content (clove_core::BranchCheck). */
export type BranchCheck = {
  branch: string;
  /** Short commit. */
  head: string;
  grade: BranchGrade;
  /** The proof that held. */
  proof: string;
  /** Newest of its tip's commit date and its reflog (unix seconds). */
  touched_at: number;
  upstream?: string;
};

/** What `remove_branches` did; kept lines read "kept feat-x: <why>". */
export type BranchRemoval = { removed: string[]; kept: string[] };

/** A process keeping a clone busy (clove_core::Holder). */
export type Holder = {
  pid: number;
  command: string;
  /** The app it runs under: Ghostty, Code. */
  app: string | null;
  /** Its folder, relative to the clone's checkout; "" at the root. */
  cwd: string | null;
  /** A shell with nothing running in it. */
  idle_shell: boolean;
};

export type BusyClone = {
  clone: string;
  holders: Holder[];
  /** "a Ghostty terminal is open in it (zsh, pid 12, in packages/api)" */
  reason: string;
  /** Marked to go on its own once nothing uses it. */
  pending: boolean;
};

/** How far a cleanup's PR check is (`cleanup-progress` events). */
export type CheckProgress = { stage: "git_hub"; branches: number } | { stage: "local"; done: number; total: number };

/**
 * Whether coding agents know clove (`clove agents`); null when none is installed.
 * `symlink`: the rest is installed, but a symlinked file needs clove's block by hand.
 */
export type AgentsState = "installed" | "outdated" | "missing" | "symlink" | null;

/** A newer clove refreshed the agent setup clove had written. */
export type AgentsUpdated = { version: string; what: string[] };

export type AgentsSetResult = {
  state: AgentsState;
  opencode_skipped: boolean;
  skipped_foreign: number;
  /** Symlinked files clove won't write through. */
  skipped_links: number;
};

/** One removal from `clove log`. */
export type Removed = {
  repo: string;
  root: string;
  at: number;
  /** "mount": an idle clone the service unmounted, files kept. */
  kind: "clone" | "worktree" | "branch" | "mount";
  name: string;
  path: string;
  branch: string | null;
  head: string | null;
  by: "hand" | "prune" | "auto-prune" | "claude-hook" | "opencode-hook" | "idle-unmount";
  reason: string | null;
  branch_deleted: boolean;
  /** The command that brings the branch back, when it was deleted. */
  restore: string | null;
  /** Its trash entry, when it went to the trash. */
  trash?: string | null;
  /** Still in the trash: it can come back with its files. */
  in_trash: boolean;
};

/** A removed clone in the trash (`clove_core::TrashItem`), with its repo. */
export type TrashRow = {
  repo: string;
  root: string;
  id: string;
  name: string;
  path: string;
  branch: string | null;
  head: string | null;
  branch_deleted: boolean;
  slot: number | null;
  at: number;
  by: Removed["by"];
  reason: string | null;
  /** What deleting it frees, its checkpoints included, as last measured. Absent until it is. */
  bytes?: number;
  /** Checkpoints that come back with it. */
  checkpoints: number;
  /** When the service or `clove gc` deletes it. */
  expires_at: number;
};

export type TrashItem = Omit<TrashRow, "repo" | "root">;

/** `clove_core::Restored`. */
export type Restored = {
  id: string;
  from: string;
  branch_created: boolean;
  /** Why it came back detached or unmounted, when it did. */
  note: string | null;
  clone: CloneInfo;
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

export type OperationTiming = { at: number; total_ms: number; method?: "trash" | "permanent" };
export type OperationStat = {
  operation: string;
  runs: number;
  median_ms: number;
  p90_ms: number;
  recent: OperationTiming[];
};
export type RepoStats = {
  repo: string;
  root: string;
  stats: Stats;
  created: Created[];
  golden_builds: GoldenBuild[];
  operations?: OperationStat[];
};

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

/** How the webview renders (`render::RenderInfo`). */
export type RenderInfo = {
  /** On the GPU, on the CPU, or not known. */
  gpu: "hardware" | "software" | "unknown";
  /** WebKit's own report (webkit://gpu), guesses from the system, or the platform itself (macOS). */
  source: "webkit" | "heuristic" | "platform";
  /** WebKit reported its DMA-BUF renderer in use, so view transitions can't hit #124. */
  view_transitions: boolean;
  /** What led there, most telling first. */
  reasons: string[];
};

/** A note to the maintainer (`clove_core::feedback::Feedback`). */
export type Feedback = {
  message: string;
  email: string | null;
  /** The details text the form showed, or null to leave it out. */
  details: string | null;
  /** A base64 PNG. */
  screenshot: string | null;
};

/** What the feedback form starts with. */
export type FeedbackDefaults = {
  /** The email given last time. */
  email: string | null;
  /** Exactly what goes with the message unless turned off. */
  details: string;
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

/** Another computer clove runs on, reached over ssh (`clove machines`). */
export type Machine = {
  name: string;
  ssh: string;
  clove?: string | null;
  icon?: string | null;
  color?: string | null;
};

/** What a machine's clove says when the app connects. */
export type Hello = { protocol: number; version: string; os: string; host: string; home: string };

/** `clove_core::UsageKind`: what an item of `clove du` is. */
export type UsageKind =
  | "golden"
  | "clone"
  | "spare"
  | "trash"
  | "shared"
  | "old_golden"
  | "leftover"
  | "slack"
  | "state"
  | "logs";

/** How far the split between items can be trusted. The total is exact either way. */
export type Split = "exact" | "approximate" | "unknown";

export type CheckpointUsage = { id: string; own_bytes: number };

/** `clove_core::UsageItem`: the items' `bytes` add up to the repo's total. */
export type UsageItem = {
  kind: UsageKind;
  name: string;
  /** Blocks no other item holds (the golden image: all its blocks). */
  bytes: number;
  /** What `du` says: shared blocks included. */
  referenced_bytes: number;
  /** Of `referenced_bytes`, the blocks shared with the current golden image. */
  shared_with_golden: number;
  /** What deleting it frees now (golden: what a refresh frees). Null: it can't go alone. */
  freed_bytes: number | null;
  path?: string;
  /** Trash entry id. */
  id?: string;
  checkpoints?: CheckpointUsage[];
};

/** `clove_core::RepoUsage` (`clove du`). */
export type RepoUsage = {
  repo: string;
  root: string;
  backend: "asif" | "sparse" | "btrfs" | null;
  total_bytes: number;
  /** The image files' sizes added up, as `du` or Finder would. */
  naive_bytes: number;
  split: Split;
  method: string;
  items: UsageItem[];
  state: string;
  measured_at: number;
  took_ms: number;
};

/** `clove_core::AllUsage` (`clove du --all-repos`). */
export type AllUsage = {
  repos: RepoUsage[];
  /** Every repo's total, plus `home_bytes`. */
  total_bytes: number;
  naive_bytes: number;
  /** clove's own files outside any repo's folder. */
  home_bytes: number;
  disk_free: number | null;
  disk_total: number | null;
};

export type InsideEntry = { name: string; bytes: number; files: number };

/** `clove_core::Inside` (`clove du --inside`): what a worktree holds, by folder. */
export type Inside = {
  what: string;
  path: string;
  /** File sizes, each hard link once. Shared blocks included. */
  bytes: number;
  files: number;
  /** What its own volume says is used (a clone on macOS). */
  volume_used?: number;
  entries: InsideEntry[];
  kinds: InsideEntry[];
  note?: string;
  took_ms: number;
};

/** `clove_core::schedule::Timer`: one thing clove does on its own, on a clock or an event. */
export type Timer = {
  /** Stable: "fetch", "golden-age", "auto-prune", "trash-expiry"; repeats for one row per clone or trash entry. */
  id: string;
  scope: "machine" | "repo" | "clone" | "trash";
  /** `every`: a loop; `after`: a deadline `period_secs` after `last`; `on_event`: no clock. */
  kind: "every" | "after" | "on_event";
  name: string;
  does: string;
  rule: string;
  period_secs?: number;
  /** What decides its timing: settings, a command, or constants. */
  controls?: Control[];
  /** Unix seconds. */
  last?: number;
  /** Unix seconds; at or before `now`: due, waiting on whatever runs it. */
  next?: number;
  /** The clone or trash entry it is about. */
  subject?: string;
  /** Why it doesn't run now. */
  off?: string;
  note?: string;
};

/**
 * `clove_core::schedule::Control`: what decides a value. A `setting` is a
 * config key (`clove config set`), a `command` a flag of a command, `fixed`
 * a constant built into clove. An empty `value`: no single value to show.
 */
export type Control = { kind: "setting" | "command" | "fixed"; name: string; value: string };

export type FlowStep = { text: string; wait?: string; controls?: Control[] };

/** `clove_core::schedule::Flow`: how a background behaviour works, step by step. */
export type Flow = { id: string; title: string; summary: string; steps: FlowStep[]; off?: string };

/** `clove schedule --json`: what runs on its own, machine-wide and per repo. */
export type Schedule = {
  now: number;
  machine: Timer[];
  repos: { repo: string; root: string; flows: Flow[]; timers: Timer[] }[];
};
