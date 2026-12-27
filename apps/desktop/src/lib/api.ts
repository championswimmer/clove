import { invoke, isTauri } from "./bridge";
import type { AppId, Cleanup, Feedback, Layer, Machine, OpRequest, Step } from "./types";

/**
 * clove-core leaves a step's defaults out of its JSON (an empty `watch` or
 * `env`, `wrap = true`) so `.clove.toml` stays short. Put them back here, once,
 * so screens can trust the type.
 */
export function normStep(s: Partial<Step> & { name: string }): Step {
  return { ...s, watch: s.watch ?? [], env: s.env ?? {}, wrap: s.wrap ?? true };
}

/** A clove older than branch cleanup sends no `branches`. */
export const withBranches = (c: Cleanup): Cleanup => ({ ...c, branches: c.branches ?? [] });

export const api = {
  repos: () => invoke("repos"),
  repoList: () => invoke("repo_list"),
  /** Icons the repo tracks that could be its mark, best first. */
  repoIcons: (root: string) => invoke("repo_icons", { root }),
  repoIcon: (root: string, path: string) => invoke("repo_icon", { root, path }),
  /** Saves the repo list's sections and order at once: ungrouped first, then each group. */
  setRepoLayout: (layout: { ungrouped: string[]; groups: { name: string; repos: string[] }[] }) =>
    invoke("set_repo_layout", layout),
  forgetCache: () => invoke("forget_cache"),
  status: (root: string) => invoke("repo_status", { root }).then((s) => ({ ...s, steps: s.steps.map(normStep) })),
  clones: (root: string, status: boolean) => invoke("clones", { root, status }),
  worktrees: (root: string, status: boolean) => invoke("worktrees", { root, status }),
  refs: (root: string) => invoke("refs", { root }),
  doctorMachine: () => invoke("doctor_machine"),
  doctorRepo: (root: string) => invoke("doctor_repo", { root }),
  gc: (root: string, apply: boolean) => invoke("gc", { root, apply }),
  mount: (root: string, name: string) => invoke("mount_clone", { root, name }),
  unmount: (root: string, name: string, force = false) => invoke("unmount_clone", { root, name, force }),
  rename: (root: string, name: string, newName: string, keepBranch: boolean, force: boolean) =>
    invoke("rename_clone", { root, name, newName, keepBranch, force }),
  /** Renames only the clone's branch; its name and folder stay. */
  renameBranch: (root: string, name: string, branch: string) => invoke("rename_branch", { root, name, branch }),
  groups: (root: string) => invoke("clone_groups", { root }),
  /** Files clones under `group`; null takes them out of theirs. */
  setGroup: (root: string, clones: string[], group: string | null) => invoke("set_group", { root, clones, group }),
  renameGroup: (root: string, name: string, newName: string) => invoke("rename_group", { root, name, newName }),
  setGroupColor: (root: string, name: string, color: string) => invoke("set_group_color", { root, name, color }),
  /** Dissolves a group; its clones stay. */
  ungroup: (root: string, name: string) => invoke("ungroup", { root, name }),
  repoCandidates: () => invoke("repo_candidates"),
  initPreview: (dir: string) => invoke("init_preview", { dir }),
  fstabPlan: (dir: string) => invoke("fstab_plan", { dir }),
  addFstabLine: (dir: string) => invoke("add_fstab_line", { dir }),
  installedApps: () => invoke("installed_apps"),
  /** The app's own icon as a data URL, or null to keep the glyph. */
  appIcon: (id: AppId) => invoke("app_icon", { id }),
  machines: () => invoke("machines"),
  /** Adds a machine, or saves the one named `previous` (renaming it). */
  saveMachine: (previous: string | null, machine: Machine) => invoke("machine_save", { previous, machine }),
  removeMachine: (name: string) => invoke("machine_remove", { name }),
  /** Connects to a machine's clove (or reuses the connection): who answered. */
  connectMachine: (name: string) => invoke("machine_connect", { name }),
  /** Installs clove's latest release there over ssh. */
  installClove: (name: string) => invoke("machine_install", { name }),
  setActiveMachine: (machine: string | null) => invoke("set_active_machine", { machine }),
  openIn: (path: string, app: AppId) => invoke("open_in", { path, app }),
  copy: (text: string) => invoke("copy_text", { text }),
  resolveInTerminal: (root: string, name: string, terminal: AppId) =>
    invoke("resolve_in_terminal", { root, name, terminal }),
  repoConfig: (root: string) =>
    invoke("repo_config", { root }).then((r) => ({
      ...r,
      config: { ...r.config, steps: r.config.steps.map(normStep) },
    })),
  editConfig: (path: string) => invoke("edit_config", { path }),
  /** Sets a setting in one config file; a null value removes it. */
  configSet: (root: string, layer: Layer, key: string, value: string | null) =>
    invoke("config_set", { root, layer, key, value }),
  serviceStatus: () => invoke("service_status"),
  serviceSet: (install: boolean) => invoke("service_set", { install }),
  agentsStatus: () => invoke("agents_status"),
  agentsSet: (install: boolean) => invoke("agents_set", { install }),
  /** Refreshes an outdated agent setup after an upgrade; what changed, once. */
  agentsUpdate: () => invoke("agents_update"),
  history: (limit: number) => invoke("history", { limit }),
  schedule: () => invoke("schedule"),
  trash: () => invoke("trash"),
  /** `query` is a trash entry id or a clone name; `asName` restores under another name. */
  restoreTrash: (root: string, query: string, asName: string | null = null) =>
    invoke("trash_restore", { root, query, asName }),
  purgeTrash: (root: string, id: string) => invoke("trash_purge", { root, id }),
  emptyTrash: (root: string, olderThan: number | null = null) => invoke("trash_empty", { root, olderThan }),
  /** What "Remove from clove" would delete, and which clones hold work. Mounts unmounted clones to look. */
  deinitPlan: (root: string) => invoke("deinit_plan", { root }),
  stats: (limit: number) => invoke("stats", { limit }),
  diskUsage: (root: string) => invoke("disk_usage", { root }),
  diskUsageAll: () => invoke("disk_usage_all"),
  /** `what`: a clone's name, `golden`, or `main` (the main checkout). */
  diskUsageInside: (root: string, what: string) => invoke("disk_usage_inside", { root, what }),
  prs: (root: string) => invoke("prs", { root }),
  checkPrs: (root: string, force = false) => invoke("check_prs", { root, force }),
  cancelRefresh: (root: string) => invoke("cancel_refresh", { root }),
  refreshProgress: (root: string) => invoke("refresh_progress", { root }),
  refreshLog: (root: string, lines = 200) => invoke("refresh_log", { root, lines }),
  branchCandidates: (root: string) => invoke("branch_candidates", { root }),
  /** Emits `cleanup-progress` ({ root, progress }) while it asks GitHub and git. */
  cleanup: (root: string, apply: boolean) => invoke("cleanup", { root, apply }).then(withBranches),
  cleanupCached: (root: string) => invoke("cleanup_cached", { root }).then((c) => c && withBranches(c)),
  removeBranches: (root: string, names: string[]) => invoke("remove_branches", { root, names }),
  cloneDiff: (root: string, name: string) => invoke("clone_diff", { root, name }),
  /** A file at `rev`, or as it is in the worktree when `rev` is null. */
  cloneFile: (root: string, name: string, rev: string | null, path: string) =>
    invoke("clone_file", { root, name, rev, path }),
  /** An image as a data URL, or null when missing, too big or not an image. */
  cloneImage: (root: string, name: string, rev: string | null, path: string) =>
    invoke("clone_image", { root, name, rev, path }),
  checkpoints: (root: string, name: string) => invoke("list_checkpoints", { root, name }),
  /** `export` lines for every variable clove's commands get in the clone (`clove env`). */
  cloneEnv: (root: string, name: string) => invoke("clone_env", { root, name }),
  /** Freezes a clone now; label null: cp-N. */
  checkpoint: (root: string, name: string, label: string | null = null) =>
    invoke("checkpoint_clone", { root, name, label }),
  dropCheckpoint: (root: string, name: string, id: string) => invoke("drop_checkpoint", { root, name, id }),
  /** Processes using each clone of the repo: one scan for all of them. */
  processes: (root: string) => invoke("clone_processes", { root }),
  /** Stops processes using a clone; pids null: every one clove may stop. */
  stopProcesses: (root: string, name: string, pids: number[] | null, kill = false) =>
    invoke("stop_processes", { root, name, pids, kill }),
  /** Agent sessions linked to each clone of the repo (refreshes the index). */
  sessions: (root: string) => invoke("clone_sessions", { root }),
  /** Setup steps learned from the agent sessions in the repo's clones (`clove suggest`). */
  suggestions: (root: string) => invoke("setup_suggestions", { root }),
  /** Adds one to the personal config for the repo; returns that file. */
  applySuggestion: (root: string, name: string) => invoke("apply_suggestion", { root, name }),
  /** The `limit` lines of a conversation before `end` (the last ones when null). */
  conversation: (id: string, end: number | null, limit = 200) =>
    invoke("session_conversation", { id, end, limit, start: null }),
  /** The `limit` lines of a conversation from `start` on: a live session's tail. */
  conversationAfter: (id: string, start: number, limit = 2000) =>
    invoke("session_conversation", { id, end: null, limit, start }),
  /** Follows a session's log: appends arrive as `conversation-appended` events. */
  watchSession: (id: string) => invoke("session_watch", { id }),
  unwatchSession: (id: string) => invoke("session_unwatch", { id }),
  /** Which of `paths` exist under `cwd` (relative, `~/` or absolute; `:line` ok), and their full paths. */
  sessionPaths: (cwd: string, paths: string[]) => invoke("session_paths", { cwd, paths }),
  /** Rejoins a session in a terminal; returns the command it ran. */
  resumeSession: (id: string, terminal: AppId) => invoke("resume_session", { id, terminal }),
  shellStatus: () => invoke("shell_status"),
  shellInstall: () => invoke("shell_install"),
  startOp: (op: OpRequest) => invoke("start_op", { op }),
  /** Asks GitHub when forced, else only when the shared cache is 5 minutes old. */
  checkUpgrade: (force: boolean) => invoke("check_upgrade", { force }),
  clearUpgradeError: () => invoke("clear_upgrade_error"),
  /** Tap, formula and service, with `upgrade-progress` events; the app stays open. */
  upgradeCli: () => invoke("upgrade_cli"),
  /** Quits; `clove upgrade` replaces the app and opens it again. */
  startUpgrade: (appOnly = false) => invoke("start_upgrade", { appOnly }),
  restartApp: () => invoke("restart_app"),
  openRelease: (url: string) => invoke("open_release", { url }),
  openUrl: (url: string) => invoke("open_url", { url }),
  /** The remembered email and the details text, sent from this computer whatever machine is shown. */
  feedbackDefaults: () => invoke("feedback_defaults"),
  /** Posts a note to the maintainer; the id the service gave it. */
  sendFeedback: (feedback: Feedback) => invoke("send_feedback", { feedback }),
  openMain: (route?: string, action?: string) => invoke("open_main", { route, action }),
  /** The welcome window: the landing page and the intro, from public/welcome/. */
  openWelcome: () => invoke("open_welcome"),
  hidePopover: () => invoke("hide_popover"),
  quit: () => invoke("quit"),
};

/** Folder picker. Returns null when cancelled. */
export async function pickFolder(title = "Choose a git repository"): Promise<string | null> {
  if (!isTauri) {
    const { mockPickFolder } = await import("@/mock/backend");
    return mockPickFolder(title);
  }
  const { open } = await import("@tauri-apps/plugin-dialog");
  const res = await open({ directory: true, multiple: false, title });
  return typeof res === "string" ? res : null;
}
