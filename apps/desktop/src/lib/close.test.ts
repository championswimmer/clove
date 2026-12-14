import { describe, expect, it } from "vitest";
import { closeSteps } from "./close";
import type { Pr } from "./types";

const pr = (state: Pr["state"]): Pr => ({ number: 7, state, head_oid: "a", title: "t", url: "u" });

describe("closeSteps", () => {
  it("lists the three things it does", () => {
    expect(closeSteps("feat-x", "feat/x", pr("open"), false)).toEqual([
      "Close PR #7 on GitHub",
      "Move feat-x to the trash (restorable from the Trash page)",
      "Delete branch feat/x, and origin/feat/x unless someone pushed to it since",
    ]);
  });

  it("leaves a merged PR and, when asked, the remote branch alone", () => {
    const steps = closeSteps("feat-x", "feat/x", pr("merged"), true);
    expect(steps[0]).toBe("PR #7 is merged already: leave it");
    expect(steps[2]).toBe("Delete branch feat/x; keep origin/feat/x");
  });

  it("says when no PR is known", () => {
    expect(closeSteps("x", null, null, false)).toEqual([
      "Close its PR on GitHub, if it has one open",
      "Move x to the trash (restorable from the Trash page)",
    ]);
  });
});
