import { describe, expect, it } from "vitest";
import { deinitSummary, needsForce, risks } from "./deinit";
import type { DeinitClone, DeinitPlan } from "./types";

const clone = (name: string, p: Partial<DeinitClone> = {}): DeinitClone => ({
  name,
  branch: name,
  dirty: false,
  unpushed: 0,
  users: [],
  ...p,
});

const plan = (clones: DeinitClone[], trash = 0): DeinitPlan => ({
  repo: "app",
  root: "/r/app",
  clones,
  trash,
  bytes: 0,
});

describe("deinit plan", () => {
  it("flags work that would be lost and busy clones", () => {
    expect(risks(clone("a"))).toEqual([]);
    expect(risks(clone("b", { dirty: true, unpushed: 2 }))).toEqual(["uncommitted changes", "2 unpushed commits"]);
    expect(risks(clone("c", { dirty: null, unpushed: null }))).toEqual(["unchecked changes", "unchecked commits"]);
    expect(risks(clone("d", { users: ["zsh (pid 1)"] }))).toEqual(["in use by zsh (pid 1)"]);
    const p = plan([clone("a"), clone("b", { unpushed: 1 })]);
    expect(needsForce(p).map((c) => c.name)).toEqual(["b"]);
  });

  it("says what goes", () => {
    expect(deinitSummary(plan([clone("a"), clone("b")], 1), "2 GB")).toBe(
      "Deletes 2 clones, the golden image and 1 trash entry, freeing 2 GB.",
    );
    expect(deinitSummary(plan([]), "1 MB")).toBe("Deletes the golden image, freeing 1 MB.");
  });
});
