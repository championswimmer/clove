import { useSyncExternalStore } from "react";
import { activeMachine, onMachineChange } from "./machine";
import { FILE_MANAGER } from "./platform";
import type { AppId } from "./types";

export type Prefs = {
  editor: AppId;
  terminal: AppId;
  diffStyle: "split" | "unified";
  diffWrap: boolean;
  diffSort: "path" | "changes";
  diffGroup: boolean;
  /** Diff view file tree width, px. */
  diffTree: number;
  sidebarCollapsed: boolean;
  /** System follows macOS/Linux appearance; light and dark pin it. */
  appearance: "system" | "light" | "dark";
  /** The chart on a repo's Disk tab. */
  diskChart: "treemap" | "radial";
};

const KEY = "clove.prefs";
const DEFAULTS: Prefs = {
  editor: "vscode",
  terminal: "terminal",
  diffStyle: "split",
  diffWrap: false,
  diffSort: "path",
  diffGroup: false,
  diffTree: 256,
  sidebarCollapsed: false,
  appearance: "system",
  diskChart: "treemap",
};
const subs = new Set<() => void>();

function read(): Prefs {
  try {
    return { ...DEFAULTS, ...JSON.parse(localStorage.getItem(KEY) ?? "{}") };
  } catch {
    return DEFAULTS;
  }
}

let current = read();

export function setPrefs(p: Partial<Prefs>) {
  current = { ...current, ...p };
  try {
    localStorage.setItem(KEY, JSON.stringify(current));
  } catch {
    // Storage can be unavailable; the choice then lasts for this session.
  }
  changed();
}

/** Calls `cb` on every change, including ones made in the app's other window. */
export function subscribePrefs(cb: () => void): () => void {
  subs.add(cb);
  return () => subs.delete(cb);
}

// The main window and the menu-bar popover share storage: keep them in step.
if (typeof window !== "undefined") {
  window.addEventListener("storage", (e) => {
    if (e.key !== KEY) return;
    current = read();
    changed();
  });
}
onMachineChange(changed);

let installedApps: AppId[] | undefined;
let snapshot: Prefs | null = null;

/** The installed apps, once known: a local-only editor's stand-in is picked among them. */
export function noteInstalledApps(apps: AppId[]) {
  installedApps = apps;
  changed();
}

function changed() {
  snapshot = null;
  for (const s of subs) s();
}

/**
 * The prefs in effect: on a remote machine a local-only editor (GoLand)
 * gives way to the first installed one that reaches it. The saved choice
 * stays, and comes back on this computer.
 */
function effective(): Prefs {
  if (snapshot) return snapshot;
  const machine = activeMachine();
  snapshot =
    machine && LOCAL_ONLY.includes(current.editor)
      ? { ...current, editor: offeredApps(EDITORS, installedApps, machine)[0] ?? "vscode" }
      : current;
  return snapshot;
}

export function usePrefs(): Prefs {
  return useSyncExternalStore((cb) => {
    subs.add(cb);
    return () => subs.delete(cb);
  }, effective);
}

export function getPrefs(): Prefs {
  return effective();
}

export const APP_LABELS: Record<AppId, string> = {
  terminal: "Terminal",
  ghostty: "Ghostty",
  iterm: "iTerm",
  warp: "Warp",
  rex: "Rex",
  kitty: "kitty",
  alacritty: "Alacritty",
  wezterm: "WezTerm",
  vscode: "VS Code",
  "vscode-insiders": "VS Code Insiders",
  cursor: "Cursor",
  windsurf: "Windsurf",
  vscodium: "VSCodium",
  zed: "Zed",
  sublime: "Sublime Text",
  xcode: "Xcode",
  intellij: "IntelliJ IDEA",
  goland: "GoLand",
  webstorm: "WebStorm",
  pycharm: "PyCharm",
  rustrover: "RustRover",
  clion: "CLion",
  phpstorm: "PhpStorm",
  rubymine: "RubyMine",
  finder: FILE_MANAGER,
};

export const EDITORS: AppId[] = [
  "vscode",
  "vscode-insiders",
  "cursor",
  "windsurf",
  "vscodium",
  "zed",
  "sublime",
  "xcode",
  "intellij",
  "goland",
  "webstorm",
  "pycharm",
  "rustrover",
  "clion",
  "phpstorm",
  "rubymine",
];
export const TERMINALS: AppId[] = ["terminal", "ghostty", "iterm", "warp", "rex", "kitty", "alacritty", "wezterm"];
/** Apps with no way to open a folder on another machine: hidden while one is active. */
export const LOCAL_ONLY: AppId[] = [
  "sublime",
  "xcode",
  "intellij",
  "goland",
  "webstorm",
  "pycharm",
  "rustrover",
  "clion",
  "phpstorm",
  "rubymine",
];

/** The apps to offer: installed ones (all while the list loads), minus the local-only ones on a remote machine. */
export function offeredApps(apps: AppId[], installed: AppId[] | undefined, machine: string | null): AppId[] {
  return apps.filter((a) => (!installed || installed.includes(a)) && !(machine && LOCAL_ONLY.includes(a)));
}
