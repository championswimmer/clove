import { describe, expect, it } from "vitest";
import {
  byRepo,
  expiresIn,
  forceText,
  isNameClash,
  justTrashed,
  keepFor,
  REMOVED_BY,
  restoreAsName,
  sortTrash,
  totalBytes,
} from "./trash";
import type { TrashRow } from "./types";

const row = (p: Partial<TrashRow>): TrashRow => ({
  repo: "mono",
  root: "/code/mono",
  id: `${p.name ?? "x"}-${p.at ?? 0}`,
  name: "x",
  path: "/code/mono.clove/x/mono",
  branch: "x",
  head: "abc",
  branch_deleted: true,
  slot: 1,
  at: 0,
  by: "hand",
  reason: null,
  bytes: 0,
  checkpoints: 0,
  expires_at: 0,
  ...p,
});

describe("trash", () => {
  it("says when an entry goes for good", () => {
    expect(expiresIn(1000 + 3 * 86_400, 1000)).toBe("deleted in 3d");
    expect(expiresIn(1000 + 5 * 3600, 1000)).toBe("deleted in 5h");
    expect(expiresIn(1000 + 30, 1000)).toBe("deleted in 1m");
    expect(expiresIn(900, 1000)).toBe("deleted at the next cleanup");
  });

  it("says how long the trash keeps a clone", () => {
    expect(keepFor(7 * 86_400)).toBe("7 days");
    expect(keepFor(86_400)).toBe("1 day");
    expect(keepFor(12 * 3600)).toBe("12 hours");
    expect(keepFor(30)).toBe("1 minute");
  });

  it("labels removals by who asked", () => {
    expect(REMOVED_BY["auto-prune"]).toBe("Auto-pruned");
    expect(REMOVED_BY.hand).toBe("Removed");
  });

  it("sums sizes and sorts and groups newest first", () => {
    const rows = [
      row({ name: "a", at: 1, bytes: 10 }),
      row({ name: "b", at: 3, bytes: 5, repo: "web", root: "/code/web" }),
      row({ name: "c", at: 2, bytes: 1 }),
    ];
    expect(totalBytes(rows)).toBe(16);
    expect(sortTrash(rows).map((r) => r.name)).toEqual(["b", "c", "a"]);
    expect(byRepo(rows).map((g) => [g.repo, g.rows.map((r) => r.name)])).toEqual([
      ["web", ["b"]],
      ["mono", ["c", "a"]],
    ]);
  });

  it("offers a free name when the old one is taken", () => {
    expect(restoreAsName("feat-x", [])).toBe("feat-x-restored");
    expect(restoreAsName("feat-x", ["feat-x-restored", "feat-x-restored-2"])).toBe("feat-x-restored-3");
    expect(isNameClash("can't restore `x` as `x`: a clone named `x` exists; `clove restore x-1 --as <new-name>`")).toBe(
      true,
    );
    expect(isNameClash("nothing named `x` in the trash")).toBe(false);
  });

  it("finds what a cleanup just trashed, newest entry per name", () => {
    const rows = [
      row({ name: "a", at: 5 }),
      row({ name: "a", at: 100 }),
      row({ name: "b", at: 100, root: "/code/web" }),
      row({ name: "c", at: 50 }),
    ];
    expect(justTrashed(rows, "/code/mono", ["a", "b", "c"], 90).map((r) => r.id)).toEqual(["a-100"]);
  });
});

describe("forceText", () => {
  it("says the trash keeps forced changes, for as long as trash.keep", () => {
    expect(forceText(false, 7 * 86_400)).toBe(
      "Remove anyway: the changes go to the trash with it, restorable for 7 days",
    );
    expect(forceText(true, 3600)).toBe("Remove anyway: the changes go to the trash with them, restorable for 1 hour");
  });
  it("says they are deleted when the trash is off", () => {
    expect(forceText(false, 0)).toBe("Delete the changes and remove anyway");
  });
});
