import { describe, expect, it } from "vitest";
import { arrange, dropIndex, moveItem, shiftFor } from "./repo-order";

const r = (root: string) => ({ root });

describe("moveItem", () => {
  it("moves one item and clamps the target", () => {
    expect(moveItem(["a", "b", "c"], 2, 0)).toEqual(["c", "a", "b"]);
    expect(moveItem(["a", "b", "c"], 0, 1)).toEqual(["b", "a", "c"]);
    expect(moveItem(["a", "b", "c"], 0, 9)).toEqual(["b", "c", "a"]);
    expect(moveItem(["a", "b"], 5, 0)).toEqual(["a", "b"]);
  });
});

describe("arrange", () => {
  it("puts the saved order first and the rest after, as they came", () => {
    const got = arrange([r("/a"), r("/b"), r("/c")], ["/c", "/gone", "/a"]);
    expect(got.map((x) => x.root)).toEqual(["/c", "/a", "/b"]);
  });
});

describe("dragging", () => {
  it("lands on the nearest slot, within the list", () => {
    expect(dropIndex(0, 40, 33, 4)).toBe(1);
    expect(dropIndex(0, 10, 33, 4)).toBe(0);
    expect(dropIndex(1, -500, 33, 4)).toBe(0);
    expect(dropIndex(1, 500, 33, 4)).toBe(3);
  });

  it("slides the rows between the start and the slot", () => {
    // 0 dragged down to 2: rows 1 and 2 move up.
    expect([0, 1, 2, 3].map((i) => shiftFor(i, 0, 2, 10))).toEqual([0, -10, -10, 0]);
    // 3 dragged up to 1: rows 1 and 2 move down.
    expect([0, 1, 2, 3].map((i) => shiftFor(i, 3, 1, 10))).toEqual([0, 10, 10, 0]);
  });
});
