// Which machine the app shows: null for this computer, else a name from
// `clove machines` (~/.config/clove/machines.toml). Kept in localStorage so
// the main window and the popover agree, and the choice survives a restart.

import { useSyncExternalStore } from "react";

const KEY = "clove.machine";
const subs = new Set<() => void>();

function read(): string | null {
  try {
    return localStorage.getItem(KEY) || null;
  } catch {
    return null;
  }
}

let active = read();

export function activeMachine(): string | null {
  return active;
}

export function setActiveMachine(name: string | null) {
  if (name === active) return;
  active = name;
  try {
    if (name) localStorage.setItem(KEY, name);
    else localStorage.removeItem(KEY);
  } catch {
    // Private mode: the choice lasts until the window reloads.
  }
  for (const f of subs) f();
}

function subscribe(f: () => void) {
  subs.add(f);
  return () => subs.delete(f);
}

// The other window changed it.
if (typeof window !== "undefined") {
  window.addEventListener("storage", (e) => {
    if (e.key !== KEY) return;
    active = e.newValue || null;
    for (const f of subs) f();
  });
}

export function useMachine(): string | null {
  return useSyncExternalStore(subscribe, activeMachine, activeMachine);
}

export function onMachineChange(f: (name: string | null) => void): () => void {
  return subscribe(() => f(active));
}
