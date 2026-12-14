import { describe, expect, it } from "vitest";
import type { Op } from "./ops";
import { backgroundBuild, buildElapsed, buildOwner, buildTime, refreshLabel, stepPosition, stepSecs } from "./refresh";
import type { RefreshProgress, RefreshStep, RepoStatus } from "./types";

const build: RefreshProgress = {
  pid: 4821,
  command: "clove refresh --all-repos --if-stale --prs",
  since: 1000,
  step: "warm generate",
  step_since: 1030,
  cancelling: false,
};
const status = { root: "/code/mono", refresh: build } as RepoStatus;
const op = (kind: "refresh" | "new", state: Op["status"] = "running") =>
  ({ req: { kind, root: "/code/mono" }, status: state }) as Op;

describe("background builds", () => {
  it("are another process's: the app's own op hides the status record", () => {
    expect(backgroundBuild(status, [])).toBe(build);
    expect(backgroundBuild(status, [op("new")])).toBe(build);
    expect(backgroundBuild(status, [op("refresh", "ok")])).toBe(build);
    expect(backgroundBuild(status, [op("refresh")])).toBeNull();
    expect(backgroundBuild({ ...status, refresh: undefined }, [])).toBeNull();
  });

  it("say who and for how long", () => {
    expect(buildOwner(build)).toBe("the background service");
    expect(buildOwner({ ...build, command: "clove refresh" })).toBe("a terminal");
    expect(buildElapsed(build, 1072_000)).toBe(42);
    expect(buildElapsed({ ...build, step_since: null }, 1072_000)).toBe(72);
    expect(buildElapsed({ ...build, step_since: null, since: null }, 1072_000)).toBeNull();
    expect(buildTime(42.7)).toBe("42s");
    expect(buildTime(185)).toBe("3m 05s");
  });
});

const step = (name: string, state: RefreshStep["state"], more: Partial<RefreshStep> = {}): RefreshStep => ({
  name,
  state,
  started_at: null,
  ms: null,
  since_gen: null,
  detail: null,
  ...more,
});

describe("a build's steps", () => {
  const steps = [
    step("clone golden", "done", { ms: 1400 }),
    step("warm pnpm", "unchanged", { since_gen: 41 }),
    step("warm generate", "running", { started_at: 1030 }),
    step("index", "pending"),
  ];

  it("say which one runs, out of how many", () => {
    expect(stepPosition(steps)).toEqual({ at: 3, of: 4 });
    expect(stepPosition(steps.map((s) => (s.state === "running" ? { ...s, state: "done" as const } : s)))).toEqual({
      at: 4,
      of: 4,
    });
    expect(stepPosition([])).toBeNull();
    expect(stepPosition(undefined)).toBeNull();
  });

  it("label the map's bulb", () => {
    expect(refreshLabel({ ...build, steps }, null)).toBe("3/4 · warm generate");
    expect(refreshLabel(build, null)).toBe("warm generate");
    expect(refreshLabel(null, "checkout")).toBe("checkout");
  });

  it("time the running one live and the others as they took", () => {
    expect(stepSecs(steps[2], 1072_000)).toBe(42);
    expect(stepSecs(steps[0], 1072_000)).toBe(1.4);
    expect(stepSecs(steps[3], 1072_000)).toBeNull();
  });
});
