import type { QueryClient } from "@tanstack/react-query";
import { beforeAll, describe, expect, it, vi } from "vitest";
import type { OpRequest } from "./types";

// Ops arrive as backend events: capture the listeners wireOps registers.
const handlers = new Map<string, (payload: unknown) => void>();
vi.mock("./bridge", () => ({
  listen: async (event: string, cb: (payload: unknown) => void) => {
    handlers.set(event, cb);
    return () => {};
  },
  invoke: async () => null,
  isTauri: false,
}));

const {
  clearFinished,
  describe: describeOp,
  dismissOp,
  doneTitle,
  forgetOp,
  getOps,
  trashId,
  wireOps,
} = await import("./ops");

const qc = { invalidateQueries: vi.fn() } as unknown as QueryClient;
const fire = (event: string, payload: unknown) => handlers.get(event)?.(payload);
const op = (id: string) => getOps().find((o) => o.id === id);

beforeAll(() => wireOps(qc, { toasts: false }));

const newClone: OpRequest = {
  kind: "new",
  root: "/code/mono",
  branch: "feat/x",
  name: null,
  detach: false,
  base: null,
};

describe("op state", () => {
  it("tracks an op from start to finish", () => {
    fire("op-started", { id: "1", at: 100, op: newClone });
    expect(op("1")).toMatchObject({ status: "running", title: "New clone", subject: "feat/x", startedAt: 100 });

    fire("op-event", { id: "1", at: 110, event: { event: "start", step: "copy" } });
    fire("op-event", { id: "1", at: 120, event: { event: "output", step: "copy", line: "ok" } });
    fire("op-event", { id: "1", at: 130, event: { event: "done", step: "copy", took: 20 } });
    fire("op-event", { id: "1", at: 140, event: { event: "skip", step: "pnpm", reason: "warm" } });
    fire("op-event", { id: "1", at: 150, event: { event: "warn", message: "slow disk" } });
    fire("op-event", { id: "1", at: 160, event: { event: "info", message: "stopped vite" } });
    fire("op-event", { id: "1", at: 170, event: { event: "start", step: "mise" } });
    fire("op-finished", { id: "1", at: 200, ok: true, error: null, result: { name: "feat-x" } });

    const done = op("1");
    expect(done?.status).toBe("ok");
    expect(done?.finishedAt).toBe(200);
    expect(done?.steps).toEqual([
      { name: "copy", start: 110, end: 130, took: 20, output: ["ok"] },
      { name: "pnpm", start: 140, end: 140, skipped: "warm", output: [] },
      { name: "mise", start: 170, end: 200, failed: false, output: [] },
    ]);
    expect(done?.warnings).toEqual(["slow disk"]);
    expect(done?.notes).toEqual(["stopped vite"]);
    expect(doneTitle(done!)).toBe("Clone feat-x is ready");
    expect(qc.invalidateQueries).toHaveBeenCalled();
  });

  it("marks the running step failed when the op fails", () => {
    fire("op-started", { id: "2", at: 300, op: { kind: "refresh", root: "/code/mono" } });
    fire("op-event", { id: "2", at: 310, event: { event: "start", step: "pnpm" } });
    fire("op-finished", { id: "2", at: 400, ok: false, error: { kind: null, message: "pnpm failed" }, result: null });
    expect(op("2")).toMatchObject({ status: "error", error: "pnpm failed" });
    expect(op("2")?.steps[0]).toMatchObject({ end: 400, failed: true });
  });

  it("ends a step whose failure only warns, and the op goes on", () => {
    fire("op-started", { id: "2w", at: 300, op: { kind: "refresh", root: "/code/mono" } });
    fire("op-event", { id: "2w", at: 310, event: { event: "start", step: "warm pnpm-web" } });
    fire("op-event", { id: "2w", at: 320, event: { event: "warn", message: "warm pnpm-web failed (exit 1)" } });
    fire("op-event", { id: "2w", at: 330, event: { event: "start", step: "index" } });
    fire("op-finished", { id: "2w", at: 400, ok: true, error: null, result: null });
    const steps = op("2w")?.steps ?? [];
    expect(steps[0]).toMatchObject({ name: "warm pnpm-web", end: 320, failed: true });
    expect(steps[1]).toMatchObject({ name: "index", end: 400, failed: false });
    forgetOp("2w");
  });

  it("keeps only the last 200 output lines of a step", () => {
    fire("op-started", { id: "3", at: 500, op: { kind: "refresh", root: "/code/mono" } });
    fire("op-event", { id: "3", at: 501, event: { event: "start", step: "build" } });
    for (let i = 0; i < 250; i++)
      fire("op-event", { id: "3", at: 502, event: { event: "output", step: "build", line: `${i}` } });
    const out = op("3")?.steps[0].output ?? [];
    expect(out).toHaveLength(200);
    expect(out[0]).toBe("50");
  });

  it("ignores events for ops it never saw start", () => {
    const before = getOps();
    fire("op-event", { id: "nope", at: 1, event: { event: "start", step: "x" } });
    expect(getOps()).toBe(before);
  });

  it("lists newest first, and dismisses, forgets and clears", () => {
    expect(getOps().map((o) => o.id)).toEqual(["3", "2", "1"]);
    dismissOp("2");
    expect(op("2")?.dismissed).toBe(true);
    forgetOp("1");
    expect(op("1")).toBeUndefined();
    clearFinished();
    expect(getOps().map((o) => o.id)).toEqual(["3"]);
  });
});

describe("removal to the trash", () => {
  it("says the clone went to the trash when the result names an entry", () => {
    const rm: OpRequest = { kind: "remove", root: "/code/mono", name: "feat-x", force: false, delete_branch: true };
    fire("op-started", { id: "t1", at: 1, op: rm });
    fire("op-finished", { id: "t1", at: 2, ok: true, error: null, result: { trash: "feat-x-1700000000" } });
    expect(trashId(op("t1")?.result)).toBe("feat-x-1700000000");
    expect(doneTitle(op("t1")!)).toBe("Moved feat-x to the trash");
    fire("op-started", { id: "t2", at: 3, op: rm });
    fire("op-finished", { id: "t2", at: 4, ok: true, error: null, result: null });
    expect(trashId(null)).toBeNull();
    expect(doneTitle(op("t2")!)).toBe("Removed feat-x");
  });
});

describe("describe", () => {
  it("names ops by what they act on", () => {
    expect(describeOp({ kind: "fork", root: "/code/mono", from: "a" })).toEqual({ title: "Fork clone", subject: "a" });
    expect(describeOp({ kind: "update", root: "/r", name: "a", step: "abort" }).title).toBe("Abort update");
    expect(describeOp({ kind: "rewind", root: "/r", name: "a", id: null, force: true })).toEqual({
      title: "Rewind (forced)",
      subject: "a to latest",
    });
    expect(describeOp({ kind: "init", root: "/code/mono/" }).subject).toBe("mono");
  });
});
