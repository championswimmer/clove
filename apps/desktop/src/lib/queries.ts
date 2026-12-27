import { type QueryClient, useMutation, useQueries, useQuery, useQueryClient } from "@tanstack/react-query";
import { useEffect, useMemo, useRef } from "react";
import { useWindowActive } from "@/hooks/use-window-active";
import { code, toast } from "@/lib/toast";
import { api } from "./api";
import { listen } from "./bridge";
import { plural } from "./format";
import { groupHex } from "./groups";
import { trimIcon } from "./icon-trim";
import { startOp } from "./ops";
import { APP_LABELS, getPrefs, noteInstalledApps } from "./prefs";
import { applyLayout, layoutOf, type RepoSection } from "./repo-groups";
import type { AppId, CloneProcess, Layer, Removed, RepoRef } from "./types";
import { setUi } from "./ui";

export const keys = {
  repos: ["repos"] as const,
  /** Under `repos`, so whatever refreshes the repos refreshes this too. */
  repoList: ["repos", "list"] as const,
  status: (root: string) => ["status", root] as const,
  /** Under `status`: whatever refreshes the status refreshes these too. */
  refreshProgress: (root: string) => ["status", root, "refresh"] as const,
  refreshLog: (root: string) => ["status", root, "refresh-log"] as const,
  clones: (root: string) => ["clones", root] as const,
  repoIcons: (root: string) => ["repo-icons", root] as const,
  repoIcon: (root: string, path: string) => ["repo-icons", root, path] as const,
  groups: (root: string) => ["groups", root] as const,
  worktrees: (root: string) => ["worktrees", root] as const,
  refs: (root: string) => ["refs", root] as const,
  doctorMachine: ["doctor", "machine"] as const,
  doctorRepo: (root: string) => ["doctor", "repo", root] as const,
  gc: (root: string) => ["gc", root] as const,
  cleanup: (root: string) => ["cleanup", root] as const,
  cleanupCached: (root: string) => ["cleanup-cached", root] as const,
  diff: (root: string, name: string) => ["diff", root, name] as const,
  checkpoints: (root: string, name: string) => ["checkpoints", root, name] as const,
  processes: (root: string) => ["processes", root] as const,
  sessions: (root: string) => ["sessions", root] as const,
  suggestions: (root: string) => ["suggestions", root] as const,
  config: (root: string) => ["config", root] as const,
  prs: (root: string) => ["prs", root] as const,
  service: ["service"] as const,
  agents: ["agents"] as const,
  agentsUpdate: ["agents-update"] as const,
  history: ["history"] as const,
  schedule: ["schedule"] as const,
  trash: ["trash"] as const,
  stats: ["stats"] as const,
  diskUsage: (root: string) => ["disk-usage", root] as const,
  diskUsageAll: ["disk-usage", "all"] as const,
  diskInside: (root: string, what: string) => ["disk-inside", root, what] as const,
  shell: ["shell"] as const,
  apps: ["apps"] as const,
  repoCandidates: ["repo-candidates"] as const,
  initPreview: (dir: string) => ["init-preview", dir] as const,
  upgrade: ["upgrade"] as const,
  deinitPlan: (root: string) => ["deinit-plan", root] as const,
  fstabPlan: (root: string) => ["fstab-plan", root] as const,
};

/**
 * Background poll. The backend's filesystem watcher sends `repos-changed` for
 * clones, golden images, fetches and PR checks (see `useRepoChanges`); this
 * catches the rest, like a clone's working tree getting dirty.
 */
export const POLL_MS = 15_000;
const PENDING_POLL_MS = 500;

/** Refetches repo data as soon as the backend sees it change on disk. */
export function useRepoChanges() {
  const qc = useQueryClient();
  useEffect(() => {
    const un = listen<{ treesOnly?: boolean } | null>("repos-changed", (change) => {
      // Edits inside working trees change clone and worktree status only.
      const only = change?.treesOnly ? ["clones", "worktrees", "diff"] : null;
      void qc.invalidateQueries({
        predicate: (q) => {
          const k = String(q.queryKey[0]);
          if (only) return only.includes(k);
          // Suggestions read agent logs: only the repo page and its dialog ask.
          // Cleanup asks GitHub and writes the PR cache, itself a change: it
          // polls on its own instead of looping here.
          return ![
            "cleanup",
            "prs-check",
            "doctor",
            "apps",
            "shell",
            "repo-candidates",
            "init-preview",
            "upgrade",
            "suggestions",
          ].includes(k);
        },
      });
    });
    return () => void un.then((f) => f());
  }, [qc]);
}

/**
 * Process scans. Each is one lsof (~130ms of CPU on macOS, whatever the
 * number of clones), so they run only while the window is in front: fast
 * while a list of processes is on screen, slow for the "in use" markers.
 */
export const PROCS_FAST_MS = 4000;
export const PROCS_SLOW_MS = 20_000;

/**
 * The processes using each clone of `root`. `fast` while a list of them
 * shows; markers poll slowly. Paused while the window is hidden or in the
 * background; refetched as it comes back, and after a stop.
 */
export function useProcesses(root: string | undefined, fast = false) {
  const active = useWindowActive();
  return useQuery({
    queryKey: keys.processes(root ?? ""),
    queryFn: () => api.processes(root as string),
    enabled: !!root,
    refetchInterval: active ? (fast ? PROCS_FAST_MS : PROCS_SLOW_MS) : false,
    staleTime: 1000,
  });
}

/** Stops processes using a clone and says how it went; `pids` null: all it may. */
export async function stopProcesses(
  qc: QueryClient,
  root: string,
  name: string,
  pids: number[] | null,
  kill = false,
  procs: CloneProcess[] = [],
) {
  const label = (pid: number) => procs.find((p) => p.pid === pid)?.label ?? `pid ${pid}`;
  try {
    const res = await api.stopProcesses(root, name, pids, kill);
    if (res.stopped.length) {
      toast.success(
        res.stopped.length === 1
          ? `Stopped ${label(res.stopped[0])}`
          : `Stopped ${plural(res.stopped.length, "process")}`,
        {
          description: res.removed.length ? `Also removed ${res.removed.join(", ")}, now unused.` : undefined,
        },
      );
    }
    if (res.running.length) {
      toast.warning(`${res.running.map(label).join(", ")} still running`, {
        description: "It ignored the request to quit.",
        duration: Number.POSITIVE_INFINITY,
        action: { label: "Force stop", onClick: () => void stopProcesses(qc, root, name, res.running, true, procs) },
      });
    }
    if (res.refused.length)
      toast.info(`Kept ${res.refused.map((r) => label(r.pid)).join(", ")}`, {
        description: res.refused.map((r) => r.reason).join(". "),
      });
  } catch (e) {
    toast.error(`Couldn't stop processes in ${name}`, { description: String(e) });
  }
  void qc.invalidateQueries({ queryKey: keys.processes(root) });
  void qc.invalidateQueries({ queryKey: keys.clones(root) });
}

/**
 * Agent sessions linked to each clone. Each call refreshes clove's index of
 * the agents' logs (milliseconds once warm; about a second the first time),
 * so it polls slowly, only while the window is in front.
 */
export const SESSIONS_MS = 60_000;

export function useSessions(root: string | undefined) {
  const active = useWindowActive();
  return useQuery({
    queryKey: keys.sessions(root ?? ""),
    queryFn: () => api.sessions(root as string),
    enabled: !!root,
    refetchInterval: active ? SESSIONS_MS : false,
    staleTime: 10_000,
  });
}

/**
 * Setup suggestions from the agent sessions in the repo's clones. Read when
 * the repo page opens and when their dialog does, never on a timer, focus or
 * file change; clove-core reads only what the logs gained since.
 */
export function useSuggestions(root: string | undefined) {
  return useQuery({
    queryKey: keys.suggestions(root ?? ""),
    queryFn: () => api.suggestions(root as string),
    enabled: !!root,
    staleTime: 0,
    refetchOnMount: true,
    refetchOnWindowFocus: false,
    refetchOnReconnect: false,
    refetchInterval: false,
  });
}

/** Adds a suggestion to the personal config for the repo, and says so. */
export function useApplySuggestion(root: string) {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: (name: string) => api.applySuggestion(root, name),
    onSuccess: (_, name) => {
      toast.success(`Added ${name}`, { description: "Refresh the golden image to build it in." });
      void qc.invalidateQueries({ queryKey: keys.suggestions(root) });
      void qc.invalidateQueries({ queryKey: keys.config(root) });
      void qc.invalidateQueries({ queryKey: keys.status(root) });
    },
    onError: (e, name) => toast.error(`Could not add ${name}`, { description: String(e) }),
  });
}

/** Rejoins a session in the preferred terminal, and says so. */
export async function resumeSession(id: string, label: string) {
  const terminal = getPrefs().terminal;
  try {
    await api.resumeSession(id, terminal);
    toast.success(`Resuming in ${APP_LABELS[terminal]}`, { description: label });
  } catch (e) {
    toast.error("Couldn't resume the session", { description: String(e) });
  }
}

/** Git repos clove could manage, scanned from the usual code folders. */
export function useRepoCandidates(enabled: boolean) {
  return useQuery({ queryKey: keys.repoCandidates, queryFn: api.repoCandidates, enabled, staleTime: 0 });
}

/** What `init` would do for `dir`; null skips. */
export function useInitPreview(dir: string | null) {
  return useQuery({
    queryKey: keys.initPreview(dir ?? ""),
    queryFn: () => api.initPreview(dir as string),
    enabled: !!dir,
    staleTime: 0,
    retry: false,
  });
}

export function useRepos() {
  return useQuery({ queryKey: keys.repos, queryFn: api.repos, refetchInterval: POLL_MS });
}

/**
 * Known repos without their status. It answers in a millisecond where
 * `useRepos` runs git in every repo, so pages and the sidebar draw from it first.
 */
export function useRepoList() {
  return useQuery({ queryKey: keys.repoList, queryFn: api.repoList, refetchInterval: POLL_MS });
}

/**
 * Saves the repo list's sections (groups and order). The cached lists take
 * the new layout at once, then reload; `done` says what changed, for a toast.
 */
export function useSetRepoLayout() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: ({ sections }: { sections: RepoSection[]; done?: string }) => api.setRepoLayout(layoutOf(sections)),
    onMutate: async ({ sections }) => {
      await qc.cancelQueries({ queryKey: keys.repos });
      await qc.cancelQueries({ queryKey: keys.repoList });
      const lists = [keys.repos, keys.repoList] as const;
      const before = lists.map((k) => qc.getQueryData<RepoRef[]>(k));
      for (const k of lists) qc.setQueryData<RepoRef[]>(k, (v) => v && applyLayout(v, sections));
      return { before };
    },
    onSuccess: (_r, { done }) => {
      if (done) toast.success(done);
    },
    onError: (e, _v, ctx) => {
      [keys.repos, keys.repoList].forEach((k, i) => {
        qc.setQueryData(k, ctx?.before[i]);
      });
      toast.error("Could not save the repo groups", { description: String(e) });
    },
    onSettled: () => {
      void qc.invalidateQueries({ queryKey: keys.repos });
      void qc.invalidateQueries({ queryKey: keys.repoList });
    },
  });
}

/** Icons the repo could use as its mark; asked for when the picker opens. */
export function useRepoIcons(root: string) {
  return useQuery({ queryKey: keys.repoIcons(root), queryFn: () => api.repoIcons(root), staleTime: 60_000 });
}

/** One icon, trimmed and squared (`trimIcon`); idle when none is picked. */
export function useRepoIconSrc(root: string, path: string | undefined) {
  return useQuery({
    queryKey: keys.repoIcon(root, path ?? ""),
    queryFn: () => api.repoIcon(root, path as string).then((d) => trimIcon(`data:${d.mime};base64,${d.base64}`)),
    enabled: !!path,
    staleTime: Number.POSITIVE_INFINITY,
    retry: false,
  });
}

/** The repo for a route id: from the repos list, or the quick list until that loads. */
export function useRepo(id: string | undefined) {
  const q = useRepos();
  const list = useRepoList();
  const repo: RepoRef | undefined = q.data?.find((r) => r.id === id) ?? list.data?.find((r) => r.id === id);
  return { ...q, isLoading: q.isLoading || list.isLoading, repo };
}

export function useStatus(root: string | undefined) {
  return useQuery({
    queryKey: keys.status(root ?? ""),
    queryFn: () => api.status(root as string),
    enabled: !!root,
    refetchInterval: POLL_MS,
  });
}

/** How often a running golden build is read while one shows. */
const REFRESH_POLL_MS = 1000;

/** The golden build running now with its steps, polled every second while `active`. */
export function useRefreshProgress(root: string | undefined, active: boolean) {
  return useQuery({
    queryKey: keys.refreshProgress(root ?? ""),
    queryFn: () => api.refreshProgress(root as string),
    enabled: !!root && active,
    refetchInterval: active ? REFRESH_POLL_MS : false,
  });
}

/** The tail of the running build's log, polled while `open`. */
export function useRefreshLog(root: string | undefined, open: boolean) {
  return useQuery({
    queryKey: keys.refreshLog(root ?? ""),
    queryFn: () => api.refreshLog(root as string, 200),
    enabled: !!root && open,
    refetchInterval: open ? REFRESH_POLL_MS : false,
  });
}

export function useClones(root: string | undefined) {
  return useQuery({
    queryKey: keys.clones(root ?? ""),
    queryFn: () => api.clones(root as string, true),
    enabled: !!root,
    // Statuses shown from the saved copy: pick up git's answers soon.
    refetchInterval: (q) => (q.state.data?.some((c) => c.status_pending) ? PENDING_POLL_MS : POLL_MS),
  });
}

/** What "Remove from clove" would delete; asked afresh each time the dialog opens. */
/** Linux: the /etc/fstab line the repo needs for clones to live in clone_root; null when it has one. */
export function useFstabPlan(root: string | undefined) {
  return useQuery({
    queryKey: keys.fstabPlan(root ?? ""),
    queryFn: () => api.fstabPlan(root as string),
    enabled: !!root,
    staleTime: 0,
    retry: false,
  });
}

export function useDeinitPlan(root: string | undefined) {
  return useQuery({
    queryKey: keys.deinitPlan(root ?? ""),
    queryFn: () => api.deinitPlan(root as string),
    enabled: !!root,
    staleTime: 0,
    gcTime: 0,
    retry: false,
  });
}

/** The repo's groups, with their colours, and the groups branch names suggest. */
export function useGroups(root: string | undefined) {
  return useQuery({
    queryKey: keys.groups(root ?? ""),
    queryFn: () => api.groups(root as string),
    enabled: !!root,
    refetchInterval: POLL_MS,
  });
}

/** The colour of each group, as a hex from the machines' palette. */
export function useGroupColors(root: string | undefined): Map<string, string> {
  const groups = useGroups(root).data?.groups;
  return useMemo(() => new Map((groups ?? []).map((g) => [g.name, groupHex(g.color)])), [groups]);
}

/** Changes groups (file, rename, recolour, dissolve), then refetches clones and groups. */
export async function changeGroups(qc: QueryClient, root: string, what: () => Promise<unknown>, done?: string) {
  // Quick as a rule; when it isn't, say it's under way rather than stay silent.
  let id: string | number | undefined;
  const slow = setTimeout(() => {
    id = toast.loading("Changing the group…");
  }, 600);
  try {
    await what();
    if (done) toast.success(done, { id });
    else if (id !== undefined) toast.dismiss(id);
  } catch (e) {
    toast.error("Could not change the group", { id, description: String(e) });
  } finally {
    clearTimeout(slow);
    void qc.invalidateQueries({ queryKey: keys.clones(root) });
    void qc.invalidateQueries({ queryKey: keys.groups(root) });
  }
}

/** The repo's plain git worktrees (ones clove didn't make). */
export function useWorktrees(root: string | undefined) {
  return useQuery({
    queryKey: keys.worktrees(root ?? ""),
    queryFn: () => api.worktrees(root as string, true),
    enabled: !!root,
    refetchInterval: POLL_MS,
  });
}

export function useRefs(root: string | undefined, enabled = true) {
  return useQuery({
    queryKey: keys.refs(root ?? ""),
    queryFn: () => api.refs(root as string),
    enabled: !!root && enabled,
    staleTime: 10_000,
  });
}

/** Existing branches worth offering for a new clone. */
export function useBranchCandidates(root: string | undefined) {
  return useQuery({
    queryKey: ["branch-candidates", root ?? ""],
    queryFn: () => api.branchCandidates(root as string),
    enabled: !!root,
    staleTime: 10_000,
  });
}

export function useRepoConfig(root: string | undefined) {
  return useQuery({
    queryKey: keys.config(root ?? ""),
    queryFn: () => api.repoConfig(root as string),
    enabled: !!root,
    refetchInterval: POLL_MS,
  });
}

/** The last PR check per clone, by clone name. */
export function usePrs(root: string | undefined) {
  return useQuery({
    queryKey: keys.prs(root ?? ""),
    queryFn: () => api.prs(root as string),
    enabled: !!root,
    refetchInterval: 15_000,
    select: (list) => new Map(list.map((m) => [m.clone, m])),
  });
}

/** Fetches PR checks into the cache; `force` asks GitHub now (⌘R, the palette). */
export async function checkPrs(qc: QueryClient, root: string, force = false) {
  const checks = await api.checkPrs(root, force);
  qc.setQueryData(keys.prs(root), checks);
  void qc.invalidateQueries({ queryKey: keys.repos });
  return checks.length;
}

/**
 * While a repo is on screen, keeps its clones' PR checks current: from the
 * service's minute-by-minute checks, or by asking GitHub when it isn't running.
 */
export function usePrCheck(root: string | undefined) {
  const qc = useQueryClient();
  return useQuery({
    queryKey: ["prs-check", root ?? ""],
    queryFn: () => checkPrs(qc, root as string),
    enabled: !!root,
    // Cheap: the backend answers from the service's cache, and asks GitHub
    // only when no check is under five minutes old (no service running).
    refetchInterval: 60_000,
    refetchOnWindowFocus: false,
    retry: false,
  });
}

/**
 * The latest release and the versions in play. Polls every 10 minutes and on
 * focus, which also notices a CLI or app upgraded by hand; GitHub itself is
 * asked every 5 minutes (clove-core's cache, shared with the CLI and TUI).
 */
export function useUpgrade() {
  return useQuery({
    queryKey: keys.upgrade,
    queryFn: () => api.checkUpgrade(false),
    refetchInterval: 10 * 60_000,
    staleTime: 60_000,
    retry: false,
  });
}

/** A forced check; says "up to date" or opens the update dialog. */
export function useCheckUpgradeNow() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: () => api.checkUpgrade(true),
    onSuccess: (s) => {
      qc.setQueryData(keys.upgrade, s);
      if (s.error) toast.error("Could not check for updates", { description: s.error });
      else if (s.available || s.restart_to) setUi({ upgrade: true });
      else toast.success(`clove ${s.current} is up to date`);
    },
    onError: (e) => toast.error("Could not check for updates", { description: String(e) }),
  });
}

export function useService() {
  return useQuery({ queryKey: keys.service, queryFn: api.serviceStatus, refetchInterval: 15_000 });
}

export function useServiceToggle() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: (install: boolean) => api.serviceSet(install),
    onSuccess: (on) =>
      toast.success(on ? "Service installed" : "Service removed", {
        description: on
          ? "It refreshes golden images after a pull and remounts clones at login."
          : "Golden images now refresh only when a new clone finds them stale.",
      }),
    onError: (e) => toast.error("Could not change the service", { description: String(e) }),
    onSettled: () => qc.invalidateQueries({ queryKey: keys.service }),
  });
}

export function useAgents() {
  return useQuery({ queryKey: keys.agents, queryFn: api.agentsStatus, staleTime: 30_000 });
}

export function useAgentsToggle() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: (install: boolean) => api.agentsSet(install),
    onSuccess: (res, install) => {
      const issues = [
        res.opencode_skipped ? "OpenCode skipped: it needs OpenCode 2.x on PATH." : "",
        res.skipped_foreign
          ? `Left ${res.skipped_foreign} file${res.skipped_foreign === 1 ? "" : "s"} clove did not write.`
          : "",
        res.skipped_links
          ? `Left ${res.skipped_links} symlinked file${res.skipped_links === 1 ? "" : "s"} alone: clove doesn't write through links. Run clove agents status for what to add by hand.`
          : "",
        install && res.state !== "installed" && res.state !== "symlink"
          ? "Some agents did not get the instructions."
          : "",
      ].filter(Boolean);
      if (issues.length) toast.warning("Agent setup needs attention", { description: issues.join(" ") });
      else
        toast.success(install ? "Coding agents now know clove" : "clove taken out of agent instructions", {
          description: install ? "Restart running sessions to pick it up." : "Agents go back to git worktree add.",
        });
    },
    onError: (e) => toast.error("Could not change agent instructions", { description: String(e) }),
    onSettled: () => qc.invalidateQueries({ queryKey: keys.agents }),
  });
}

/**
 * Keeps the agent setup current after an upgrade, as the CLI does on start,
 * and says once what it refreshed (here or in the service).
 */
export function useAgentsUpdateToasts() {
  const qc = useQueryClient();
  const { data } = useQuery({
    queryKey: keys.agentsUpdate,
    queryFn: api.agentsUpdate,
    refetchInterval: 10 * 60_000,
    refetchOnWindowFocus: false,
    retry: false,
  });
  useEffect(() => {
    if (!data) return;
    toast.info(`Agent setup updated for clove ${data.version}`, {
      id: "agents-update",
      description: "Restart running agent sessions to pick it up.",
    });
    void qc.invalidateQueries({ queryKey: keys.agents });
  }, [data, qc]);
}

/** What clove removed in every repo, newest first. */
export function useTrash() {
  return useQuery({ queryKey: keys.trash, queryFn: () => api.trash(), refetchInterval: POLL_MS });
}

export function useHistory() {
  return useQuery({ queryKey: keys.history, queryFn: () => api.history(50), refetchInterval: POLL_MS });
}

/** The schedule page's timers and flows; countdowns tick between polls on the client. */
export function useSchedule() {
  return useQuery({ queryKey: keys.schedule, queryFn: () => api.schedule(), refetchInterval: 20_000 });
}

/**
 * Announces clones the service auto-pruned while the app is open. What
 * happened before shows on the Cleanup page.
 */
export function useAutoPruneToasts() {
  const { data } = useHistory();
  // Keyed by clone, not time: an entry seen once never toasts again.
  const seen = useRef<Set<string> | null>(null);
  useEffect(() => {
    if (!data) return;
    const key = (e: Removed) => `${e.root}/${e.name}@${e.head ?? ""}`;
    if (seen.current) {
      const known = seen.current;
      const pruned = data.filter((e: Removed) => e.by === "auto-prune" && !known.has(key(e)));
      if (pruned.length)
        toast.info(
          pruned.length === 1 ? `Auto-pruned ${pruned[0].name}` : `Auto-pruned ${pruned.length} merged clones`,
          {
            id: "auto-prune",
            description: pruned.length === 1 ? (pruned[0].reason ?? undefined) : pruned.map((e) => e.name).join(", "),
          },
        );
    }
    seen.current = new Set([...(seen.current ?? []), ...data.map(key)]);
  }, [data]);
}

export function useShell() {
  return useQuery({ queryKey: keys.shell, queryFn: api.shellStatus, staleTime: 30_000 });
}

export function useShellInstall() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: api.shellInstall,
    onSuccess: (s) => {
      qc.setQueryData(keys.shell, s);
      toast.success(`Added to ${s.rc?.replace(/^\/Users\/[^/]+/, "~") ?? "your shell rc"}`, {
        description: "Open a new terminal to use it",
      });
    },
    onError: (e) => toast.error("Could not set up the shell integration", { description: String(e) }),
  });
}

/** Writes one setting to one config file (null removes it), then refetches the config. */
export function useConfigSet(root: string) {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: (v: { layer: Layer; key: string; value: string | null; layerLabel: string }) =>
      api.configSet(root, v.layer, v.key, v.value),
    onSuccess: (msg, v) => toast.success(msg, { description: `Saved to ${v.layerLabel}` }),
    onError: (e, v) => toast.error(`Could not save ${v.key}`, { description: String(e) }),
    onSettled: () => qc.invalidateQueries({ queryKey: keys.config(root) }),
  });
}

/**
 * Before the first build: sets where clones live in your config for the repo
 * (null resets it), then reads the preview again so it shows the new folder.
 * Errors stay with the caller, to show next to the field.
 */
export function useLiveInSet(root: string) {
  const qc = useQueryClient();
  return useMutation({
    mutationKey: ["live-in", root],
    mutationFn: (value: string | null) => api.configSet(root, "you", "clone_root", value),
    onSuccess: () => qc.invalidateQueries({ queryKey: [keys.initPreview("")[0]] }),
  });
}

export async function editConfig(path: string) {
  try {
    await api.editConfig(path);
  } catch (e) {
    toast.error("Could not open the config file", { description: String(e) });
  }
}

export function useInstalledApps() {
  return useQuery({
    queryKey: keys.apps,
    queryFn: async () => {
      const apps = await api.installedApps();
      noteInstalledApps(apps);
      return apps;
    },
    staleTime: 60_000,
  });
}

/** An app's own icon (a data URL), null when it has none; read once per session. */
export function useAppIcon(id: AppId) {
  return useQuery({
    queryKey: [...keys.apps, "icon", id],
    queryFn: () => api.appIcon(id),
    staleTime: Number.POSITIVE_INFINITY,
    retry: false,
  });
}

export function useMountToggle(root: string) {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: ({ name, mounted }: { name: string; mounted: boolean }) =>
      mounted ? api.unmount(root, name) : api.mount(root, name).then(() => undefined),
    onError: (e, v) =>
      toast.error(v.mounted ? `Could not unmount ${v.name}` : `Could not mount ${v.name}`, {
        description: String(e),
      }),
    onSettled: () => qc.invalidateQueries(),
  });
}

export async function openIn(path: string, app: AppId) {
  try {
    await api.openIn(path, app);
  } catch (e) {
    toast.error(`Could not open in ${APP_LABELS[app]}`, { description: String(e) });
  }
}

export async function copyText(text: string, label: string) {
  try {
    await api.copy(text);
    toast(label, { id: "copied", description: code(text) });
  } catch (e) {
    toast.error("Could not copy", { description: String(e) });
  }
}

export const copyPath = (path: string) => copyText(path, "Path copied");

/** A clone's patch; refetched when its tree changes, like the clone list. */
export function useCloneDiff(root: string | undefined, name: string) {
  return useQuery({
    queryKey: keys.diff(root ?? "", name),
    queryFn: () => api.cloneDiff(root as string, name),
    enabled: !!root,
    refetchInterval: POLL_MS,
    retry: false,
  });
}

/** Clone timings per repo (`clove stats --all-repos`). */
export function useStats() {
  return useQuery({ queryKey: keys.stats, queryFn: () => api.stats(12), refetchInterval: POLL_MS });
}

/** A clone's checkpoints, oldest first. */
export function useCheckpoints(root: string | undefined, name: string | undefined) {
  return useQuery({
    queryKey: keys.checkpoints(root ?? "", name ?? ""),
    queryFn: () => api.checkpoints(root as string, name as string),
    enabled: !!root && !!name,
    staleTime: 0,
  });
}

/** Freezes a clone as it is now (~50ms, so no op card): a toast says so. */
export async function checkpointNow(qc: QueryClient, root: string, name: string) {
  try {
    const cp = await api.checkpoint(root, name);
    toast.success(`Saved checkpoint ${cp.id} of ${name}`);
  } catch (e) {
    toast.error(`Could not checkpoint ${name}`, { description: String(e) });
  } finally {
    void qc.invalidateQueries({ queryKey: keys.clones(root) });
    void qc.invalidateQueries({ queryKey: keys.checkpoints(root, name) });
  }
}

/** Forks a clone on a generated name (`<name>-a`, its branch `<branch>-a`). */
export function forkClone(root: string, from: string) {
  startOp({ kind: "fork", root, from }).catch((e) => toast.error(`Could not fork ${from}`, { description: String(e) }));
}

/** Where a repo's disk goes (`clove du`). The backend reuses a measure for a minute. */
export function useDiskUsage(root: string | undefined) {
  return useQuery({
    queryKey: keys.diskUsage(root ?? ""),
    queryFn: () => api.diskUsage(root ?? ""),
    enabled: !!root,
    staleTime: 30_000,
    refetchInterval: 60_000,
  });
}

/** Each repo's `clove du`, measured in parallel, sharing the cache with the repo's Disk tab. */
export function useDiskUsages(roots: string[]) {
  return useQueries({
    queries: roots.map((root) => ({
      queryKey: keys.diskUsage(root),
      queryFn: () => api.diskUsage(root),
      staleTime: 30_000,
      refetchInterval: 60_000,
    })),
  });
}

/** Every repo's disk usage, and the disk they are on (`clove du --all-repos`). */
export function useDiskUsageAll(enabled = true) {
  return useQuery({
    queryKey: keys.diskUsageAll,
    queryFn: () => api.diskUsageAll(),
    enabled,
    staleTime: 30_000,
    refetchInterval: 60_000,
  });
}

/** What a clone, `golden` or `main` holds, by folder. Walks every file, so only on demand. */
export function useDiskInside(root: string, what: string | null) {
  return useQuery({
    queryKey: keys.diskInside(root, what ?? ""),
    queryFn: () => api.diskUsageInside(root, what ?? ""),
    enabled: !!what,
    staleTime: 5 * 60_000,
  });
}
