import { describe, expect, it } from "vitest";
import { cloneState } from "@/components/map/geometry";
import { attentionOf, attentionText } from "./attention";
import type { CloneInfo, Pr } from "./types";

const pr = (p: Partial<Pr>): Pr => ({ number: 42, state: "open", head_oid: "abc", title: "t", url: "u", ...p });
const failing = {
  reasons: [{ kind: "checks_failing" as const, jobs: ["rust-linux"] }, { kind: "changes_requested" as const }],
  summary: "CI failing in rust-linux; review requests changes",
};

describe("attention", () => {
  it("names the PR and what it needs", () => {
    expect(attentionText(pr({ attention: failing }))).toBe("PR #42: CI failing in rust-linux; review requests changes");
  });

  it("is quiet for green, merged, missing and old-cache PRs", () => {
    expect(attentionOf(pr({ attention: null }))).toBeNull();
    expect(attentionOf(pr({}))).toBeNull();
    expect(attentionOf(pr({ state: "merged", attention: failing }))).toBeNull();
    expect(attentionText(null)).toBeNull();
  });

  it("leads the map's state line with a rose PR number", () => {
    const c = { mounted: true, failed_steps: [], dirty: true, ahead: 2, behind: 0 } as unknown as CloneInfo;
    expect(cloneState(c, pr({ attention: failing }))[0]).toEqual({ text: "42!", tone: "rose", pr: "open" });
    expect(cloneState(c, pr({})).at(-1)).toEqual({ text: "42", pr: "open" });
  });
});
