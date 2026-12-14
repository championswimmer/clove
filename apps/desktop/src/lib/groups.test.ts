import { describe, expect, it } from "vitest";
import { clone } from "@/test/fixtures";
import { sections, sharedGroup, suggestionFor } from "./groups";

describe("groups", () => {
  it("splits by group, groups by name, the ungrouped last, order kept", () => {
    const rows = [clone("a"), clone("b", { group: "z" }), clone("c", { group: "m" }), clone("d", { group: "z" })];
    expect(sections(rows, (c) => c.group).map((s) => [s.group, s.items.map((c) => c.name)])).toEqual([
      ["m", ["c"]],
      ["z", ["b", "d"]],
      [null, ["a"]],
    ]);
  });

  it("finds a clone's suggestion and the group clones share", () => {
    const s = [{ name: "billing", clones: ["a", "b"], existing: false }];
    expect(suggestionFor("b", s)?.name).toBe("billing");
    expect(suggestionFor("c", s)).toBeUndefined();
    expect(sharedGroup([clone("a", { group: "x" }), clone("b", { group: "x" })])).toBe("x");
    expect(sharedGroup([clone("a", { group: "x" }), clone("b")])).toBeNull();
  });
});
