import { describe, expect, it } from "vitest";
import { busyNote, keptBusy, progressText, staleNote } from "./cleanup";

describe("cleanup progress", () => {
  it("says what the check waits on", () => {
    expect(progressText(undefined)).toBe("Looking at clones…");
    expect(progressText({ stage: "git_hub", branches: 1 })).toBe("Asking GitHub about 1 branch…");
    expect(progressText({ stage: "git_hub", branches: 13 })).toBe("Asking GitHub about 13 branches…");
    expect(progressText({ stage: "local", done: 5, total: 9 })).toBe("Checking 9 merged clones for changes… 5 of 9");
    expect(progressText({ stage: "local", done: 0, total: 0 })).toBe("Finishing…");
  });

  it("dates the replayed check", () => {
    const now = Math.floor(Date.now() / 1000);
    expect(staleNote(now - 180)).toBe("PR states from 3m ago, checking…");
    expect(staleNote(now)).toBe("PR states from a moment ago, checking…");
    expect(staleNote(null)).toBe("PR states from the last check, checking…");
  });
});

describe("busy clones", () => {
  const b = {
    clone: "my-feature",
    holders: [{ pid: 71193, command: "zsh", app: "Ghostty", cwd: "packages/api", idle_shell: true }],
    reason: "a Ghostty terminal is open in it (zsh, pid 71193, in packages/api)",
    pending: true,
  };

  it("names the app and the process, short", () => {
    expect(busyNote(b)).toBe("busy: Ghostty · zsh 71193");
    expect(busyNote({ ...b, holders: [{ ...b.holders[0], app: null }] })).toBe("busy: zsh 71193");
    expect(busyNote({ ...b, holders: [] })).toBe("busy");
  });

  it("says who holds it and the way out, without the tool's output", () => {
    expect(keptBusy(b)).toEqual({
      title: "Kept my-feature",
      description: "A Ghostty terminal is open in it (zsh, pid 71193, in packages/api). Close it, or force remove.",
    });
  });
});
