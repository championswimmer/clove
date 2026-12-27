// What can be done to a clone, defined once. The row's menu and keys, the
// map's ring and inspector, the command palette and the popover all render
// from this list; each picks the actions it shows and how.

import {
  Activity,
  Code,
  Copy,
  FileDiff,
  FolderInput,
  FolderOpen,
  GitBranch,
  GitFork,
  GitPullRequestArrow,
  GitPullRequestClosed,
  HardDrive,
  History,
  type LucideIcon,
  MessagesSquare,
  PencilLine,
  Sparkles,
  SquareTerminal,
  Trash2,
  Undo2,
  Unplug,
} from "lucide-react";
import { forksOf, lineageOf } from "@/components/map/lineage";
import { resolverName } from "./ops";
import { FILE_MANAGER, isMac } from "./platform";
import { APP_LABELS } from "./prefs";
import type { AppId, CloneInfo, OpRequest, SessionLink } from "./types";
import type { UiState } from "./ui";

export type CloneActionId =
  | "open-editor"
  | "open-terminal"
  | "reveal"
  | "diff"
  | "sessions"
  | "copy-path"
  | "copy-branch"
  | "resolve"
  | "continue-update"
  | "abort-update"
  | "update"
  | "processes"
  | "checkpoint"
  | "rewind"
  | "fork"
  | "mount"
  | "rename"
  | "group"
  | "close"
  | "remove";

/** Menus put a separator between groups. */
export type CloneActionGroup = "open" | "copy" | "update" | "lineage" | "disk";

export type CloneAction = {
  id: CloneActionId;
  label: string;
  icon: LucideIcon;
  group: CloneActionGroup;
  /** In `Shortcut` notation ("enter", "t", "mod+backspace"); the list's keys run them. */
  keys?: string[];
  /** Shown where a shortcut would be when there is none, e.g. a checkpoint count. */
  hint?: string;
  enabled: boolean;
  destructive?: boolean;
  run: () => void;
};

/** Everything the actions do, so tests can stand in for the app. */
export type CloneEffects = {
  openIn: (path: string, app: AppId) => void;
  copyText: (text: string, toast: string) => void;
  openDiff: (c: CloneInfo) => void;
  openSessions: (clone: string, id?: string) => void;
  startOp: (req: OpRequest) => void;
  resolve: (root: string, name: string) => void;
  checkpoint: (root: string, name: string) => void;
  fork: (root: string, from: string) => void;
  mount: (v: { name: string; mounted: boolean }) => void;
  setUi: (p: Partial<UiState>) => void;
  setBulbs: (root: string, names: string[], open: boolean) => void;
};

export type CloneActionEnv = {
  root: string;
  /** Every clone of the repo: Remove offers the clone's forks, Fork unfolds its lineage. */
  clones: CloneInfo[];
  editor: AppId;
  terminal: AppId;
  /** Its agent sessions; undefined while unknown. */
  links?: SessionLink[];
  /** The repo's conflict resolver (`update.resolver`), when one is set. */
  resolver?: string | null;
};

export function cloneActions(c: CloneInfo, env: CloneActionEnv, fx: CloneEffects): CloneAction[] {
  const { root } = env;
  const n = c.checkpoints ?? 0;
  const links = env.links;
  const out: CloneAction[] = [
    {
      id: "open-editor",
      label: `Open in ${APP_LABELS[env.editor]}`,
      icon: Code,
      group: "open",
      keys: ["enter", "e"],
      enabled: true,
      run: () => fx.openIn(c.path, env.editor),
    },
    {
      id: "open-terminal",
      label: `Open in ${APP_LABELS[env.terminal]}`,
      icon: SquareTerminal,
      group: "open",
      keys: ["t"],
      enabled: true,
      run: () => fx.openIn(c.path, env.terminal),
    },
    {
      id: "reveal",
      label: `Reveal in ${FILE_MANAGER}`,
      icon: FolderOpen,
      group: "open",
      keys: ["f"],
      enabled: true,
      run: () => fx.openIn(c.path, "finder"),
    },
    {
      id: "diff",
      label: "View changes",
      icon: FileDiff,
      group: "open",
      keys: ["d"],
      enabled: c.mounted,
      run: () => fx.openDiff(c),
    },
    {
      id: "sessions",
      label: links?.length === 0 ? "No agent sessions" : "Agent sessions…",
      icon: MessagesSquare,
      group: "open",
      enabled: links?.length !== 0,
      // One readable session opens its conversation; more open the list.
      run: () =>
        links?.length === 1 && links[0].can_read ? fx.openSessions(c.name, links[0].id) : fx.openSessions(c.name),
    },
    {
      id: "copy-path",
      label: "Copy path",
      icon: Copy,
      group: "copy",
      keys: ["c"],
      enabled: true,
      run: () => fx.copyText(c.path, "Path copied"),
    },
  ];
  const branch = c.branch;
  if (branch)
    out.push({
      id: "copy-branch",
      label: "Copy branch name",
      icon: GitBranch,
      group: "copy",
      enabled: true,
      run: () => fx.copyText(branch, "Branch copied"),
    });
  if (c.operation) {
    const resolver = env.resolver;
    if (resolver)
      out.push({
        id: "resolve",
        label: `Resolve with ${resolverName(resolver)}`,
        icon: Sparkles,
        group: "update",
        enabled: true,
        run: () => fx.resolve(root, c.name),
      });
    out.push(
      {
        id: "continue-update",
        label: "Continue update",
        icon: GitPullRequestArrow,
        group: "update",
        enabled: true,
        run: () => fx.startOp({ kind: "update", root, name: c.name, step: "continue" }),
      },
      {
        id: "abort-update",
        label: "Abort update",
        icon: Undo2,
        group: "update",
        enabled: true,
        run: () => fx.startOp({ kind: "update", root, name: c.name, step: "abort" }),
      },
    );
  } else {
    // clove mounts an unmounted clone to update it: only a branch is needed.
    out.push({
      id: "update",
      label: "Update to latest base",
      icon: GitPullRequestArrow,
      group: "update",
      keys: ["u"],
      enabled: !!c.branch,
      run: () => fx.startOp({ kind: "update", root, name: c.name }),
    });
  }
  if (c.mounted)
    out.push({
      id: "processes",
      label: "Processes…",
      icon: Activity,
      group: "lineage",
      enabled: true,
      run: () => fx.setUi({ processes: { root, clone: c.name } }),
    });
  out.push({
    id: "checkpoint",
    label: "Checkpoint",
    icon: History,
    group: "lineage",
    enabled: true,
    run: () => fx.checkpoint(root, c.name),
  });
  if (n)
    out.push({
      id: "rewind",
      label: "Rewind…",
      icon: Undo2,
      group: "lineage",
      hint: `${n}`,
      enabled: true,
      run: () => fx.setUi({ rewind: { root, clone: c } }),
    });
  out.push(
    {
      id: "fork",
      label: "Fork",
      icon: GitFork,
      group: "lineage",
      enabled: true,
      // Unfold its lineage, so the new fork shows on the map and in the list.
      run: () => {
        fx.setBulbs(root, lineageOf(env.clones, c.name), true);
        fx.fork(root, c.name);
      },
    },
    {
      id: "mount",
      label: c.mounted ? "Unmount" : "Mount",
      icon: c.mounted ? Unplug : HardDrive,
      group: "disk",
      keys: ["m"],
      enabled: true,
      run: () => fx.mount({ name: c.name, mounted: c.mounted }),
    },
    {
      id: "rename",
      label: "Rename…",
      icon: PencilLine,
      group: "disk",
      keys: ["r"],
      enabled: true,
      run: () => fx.setUi({ rename: { root, clone: c } }),
    },
    {
      id: "group",
      label: "Move to group…",
      icon: FolderInput,
      group: "disk",
      keys: ["g"],
      enabled: true,
      run: () => fx.setUi({ groupPick: { root, clones: [c.name] } }),
    },
    {
      id: "close",
      label: "Close PR and remove…",
      icon: GitPullRequestClosed,
      group: "disk",
      enabled: !!c.branch,
      destructive: true,
      run: () => fx.setUi({ close: { root, clone: c } }),
    },
    {
      id: "remove",
      label: "Remove clone…",
      icon: Trash2,
      group: "disk",
      keys: ["mod+backspace"],
      enabled: true,
      destructive: true,
      run: () => fx.setUi({ remove: { root, clones: [c], forks: forksOf(env.clones, c.name) } }),
    },
  );
  return out;
}

export type RepoOpenAction = {
  id: "open-editor" | "open-terminal" | "reveal";
  label: string;
  icon: LucideIcon;
  run: () => void;
};

/** The repo's own checkout (its root, not a clone) in the editor, the terminal or the file manager. */
export function repoOpenActions(
  root: string,
  apps: { editor: AppId; terminal: AppId },
  openIn: (path: string, app: AppId) => void,
): RepoOpenAction[] {
  return [
    {
      id: "open-editor",
      label: `Open repo in ${APP_LABELS[apps.editor]}`,
      icon: Code,
      run: () => openIn(root, apps.editor),
    },
    {
      id: "open-terminal",
      label: `Open repo in ${APP_LABELS[apps.terminal]}`,
      icon: SquareTerminal,
      run: () => openIn(root, apps.terminal),
    },
    { id: "reveal", label: `Reveal repo in ${FILE_MANAGER}`, icon: FolderOpen, run: () => openIn(root, "finder") },
  ];
}

export const pick = (actions: CloneAction[], id: CloneActionId) => actions.find((a) => a.id === id);

/** The enabled action a key press runs, if any. `key` is `KeyboardEvent.key`. */
export function actionForKey(actions: CloneAction[], key: string, mod: boolean): CloneAction | undefined {
  const k = `${mod ? "mod+" : ""}${key.toLowerCase()}`;
  return actions.find((a) => a.enabled && a.keys?.includes(k));
}

/** A menu's shortcut text: ↵, T, ⌘⌫. */
export function shortcutText(keys: string[] | undefined): string | undefined {
  const k = keys?.[0];
  if (!k) return undefined;
  if (k === "enter") return "↵";
  if (k === "mod+backspace") return isMac ? "⌘⌫" : "Ctrl+⌫";
  return k.toUpperCase();
}
