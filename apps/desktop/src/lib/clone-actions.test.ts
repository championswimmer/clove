import { describe, expect, it, vi } from "vitest";
import { clone, link } from "@/test/fixtures";
import {
  actionForKey,
  type CloneActionEnv,
  type CloneEffects,
  cloneActions,
  pick,
  repoOpenActions,
} from "./clone-actions";
import { FILE_MANAGER } from "./platform";
import type { CloneInfo } from "./types";

const fx = (): CloneEffects => ({
  openIn: vi.fn(),
  copyText: vi.fn(),
  openDiff: vi.fn(),
  openSessions: vi.fn(),
  startOp: vi.fn(),
  resolve: vi.fn(),
  checkpoint: vi.fn(),
  fork: vi.fn(),
  mount: vi.fn(),
  setUi: vi.fn(),
  setBulbs: vi.fn(),
});

const env = (clones: CloneInfo[], over: Partial<CloneActionEnv> = {}): CloneActionEnv => ({
  root: "/r",
  clones,
  editor: "vscode",
  terminal: "ghostty",
  ...over,
});

const ids = (c: CloneInfo, e = env([c])) => cloneActions(c, e, fx()).map((a) => a.id);
const enabled = (c: CloneInfo, id: string, e = env([c])) => cloneActions(c, e, fx()).find((a) => a.id === id)?.enabled;

describe("clone actions", () => {
  it("offers update on a branch, mounted or not", () => {
    expect(enabled(clone("a"), "update")).toBe(true);
    expect(enabled(clone("a", { mounted: false }), "update")).toBe(true);
  });

  it("disables update on a detached clone", () => {
    expect(enabled(clone("a", { branch: null }), "update")).toBe(false);
  });

  it("swaps update for continue and abort mid-conflict, with the resolver when set", () => {
    const c = clone("a", { operation: "rebase" });
    expect(ids(c)).not.toContain("update");
    expect(ids(c)).toEqual(expect.arrayContaining(["continue-update", "abort-update"]));
    expect(ids(c)).not.toContain("resolve");
    const withResolver = cloneActions(c, env([c], { resolver: "claude --model opus" }), fx());
    expect(pick(withResolver, "resolve")?.label).toBe("Resolve with Claude");
  });

  it("disables changes on an unmounted clone and hides its processes", () => {
    const c = clone("a", { mounted: false });
    expect(enabled(c, "diff")).toBe(false);
    expect(ids(c)).not.toContain("processes");
    expect(pick(cloneActions(c, env([c]), fx()), "mount")?.label).toBe("Mount");
  });

  it("offers rewind only with checkpoints, its count as the hint", () => {
    expect(ids(clone("a"))).not.toContain("rewind");
    const c = clone("a", { checkpoints: 3 });
    expect(pick(cloneActions(c, env([c]), fx()), "rewind")?.hint).toBe("3");
  });

  it("copies the branch name only when there is one", () => {
    expect(ids(clone("a"))).toContain("copy-branch");
    expect(ids(clone("a", { branch: null }))).not.toContain("copy-branch");
  });

  it("disables sessions only once they're known to be none", () => {
    expect(enabled(clone("a"), "sessions")).toBe(true);
    expect(enabled(clone("a"), "sessions", env([clone("a")], { links: [] }))).toBe(false);
  });

  it("opens a single readable session directly, else the list", () => {
    const c = clone("a");
    const f = fx();
    pick(cloneActions(c, env([c], { links: [link("s1")] }), f), "sessions")?.run();
    expect(f.openSessions).toHaveBeenCalledWith("a", "s1");
    const g = fx();
    pick(cloneActions(c, env([c], { links: [link("s1"), link("s2")] }), g), "sessions")?.run();
    expect(g.openSessions).toHaveBeenCalledWith("a");
  });

  it("removes a clone with its forks, deepest first", () => {
    const a = clone("a");
    const b = clone("b", { forked_from: "a", created_at: 2 });
    const c = clone("c", { forked_from: "b", created_at: 3 });
    const f = fx();
    pick(cloneActions(a, env([a, b, c]), f), "remove")?.run();
    expect(f.setUi).toHaveBeenCalledWith({ remove: { root: "/r", clones: [a], forks: [c, b] } });
  });

  it("unfolds a clone's lineage before forking it", () => {
    const a = clone("a");
    const b = clone("b", { forked_from: "a" });
    const f = fx();
    pick(cloneActions(b, env([a, b]), f), "fork")?.run();
    expect(f.setBulbs).toHaveBeenCalledWith("/r", ["b", "a"], true);
    expect(f.fork).toHaveBeenCalledWith("/r", "b");
  });

  it("maps keys to enabled actions", () => {
    const c = clone("a");
    const list = cloneActions(c, env([c]), fx());
    expect(actionForKey(list, "U", false)?.id).toBe("update");
    expect(actionForKey(list, "Enter", false)?.id).toBe("open-editor");
    expect(actionForKey(list, "e", false)?.id).toBe("open-editor");
    expect(actionForKey(list, "Backspace", true)?.id).toBe("remove");
    expect(actionForKey(list, "Backspace", false)).toBeUndefined();
    expect(actionForKey(list, "c", true)).toBeUndefined();
    const off = clone("b", { mounted: false });
    expect(actionForKey(cloneActions(off, env([off]), fx()), "d", false)).toBeUndefined();
  });

  it("offers close PR on a branch, opening its dialog", () => {
    const c = clone("a");
    const f = fx();
    const close = pick(cloneActions(c, env([c]), f), "close");
    expect(close?.destructive).toBe(true);
    close?.run();
    expect(f.setUi).toHaveBeenCalledWith({ close: { root: "/r", clone: c } });
    expect(enabled(clone("b", { branch: null }), "close")).toBe(false);
  });

  it("starts an update op for the clone", () => {
    const c = clone("a");
    const f = fx();
    actionForKey(cloneActions(c, env([c]), f), "u", false)?.run();
    expect(f.startOp).toHaveBeenCalledWith({ kind: "update", root: "/r", name: "a" });
  });
});

describe("repo open actions", () => {
  it("open the repo's root, not a clone, in the editor, terminal and file manager", () => {
    const openIn = vi.fn();
    const list = repoOpenActions("/r", { editor: "vscode", terminal: "ghostty" }, openIn);
    expect(list.map((a) => a.label)).toEqual([
      "Open repo in VS Code",
      "Open repo in Ghostty",
      `Reveal repo in ${FILE_MANAGER}`,
    ]);
    for (const a of list) a.run();
    expect(openIn.mock.calls).toEqual([
      ["/r", "vscode"],
      ["/r", "ghostty"],
      ["/r", "finder"],
    ]);
  });
});
