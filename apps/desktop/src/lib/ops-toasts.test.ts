import type { QueryClient } from "@tanstack/react-query";
import { beforeAll, describe, expect, it, vi } from "vitest";

const handlers = new Map<string, (payload: unknown) => void>();
vi.mock("./bridge", () => ({
  listen: async (event: string, cb: (payload: unknown) => void) => {
    handlers.set(event, cb);
    return () => {};
  },
  invoke: async () => null,
  isTauri: false,
}));
const toast = Object.assign(vi.fn(), { success: vi.fn(), info: vi.fn(), warning: vi.fn(), error: vi.fn() });
vi.mock("./toast", () => ({ toast }));

const { getOps, wireOps } = await import("./ops");

const qc = { invalidateQueries: vi.fn() } as unknown as QueryClient;
const fire = (event: string, payload: unknown) => handlers.get(event)?.(payload);

beforeAll(() => wireOps(qc, { toasts: true, opCards: true }));

const remove = (id: string, name: string) => {
  fire("op-started", { id, at: 1, op: { kind: "remove", root: "/code/app", name } });
  fire("op-finished", { id, at: 2, ok: true, error: null, result: { trash: `${name}-1` } });
};

describe("removal toasts", () => {
  it("folds removals into one trash toast with one Undo, and drops their op cards", () => {
    remove("r1", "a");
    remove("r2", "b");
    expect(toast.success).toHaveBeenCalledTimes(2);
    const [title, opts] = toast.success.mock.calls[1];
    expect(title).toBe("Moved 2 clones to the trash");
    expect(opts).toMatchObject({ id: "trash:/code/app", description: "a, b", action: { label: "Undo" } });
    expect(toast.success.mock.calls[0][1].id).toBe(opts.id);
    expect(
      getOps()
        .filter((o) => o.id === "r1" || o.id === "r2")
        .every((o) => o.dismissed),
    ).toBe(true);

    // Once that toast is gone, the next removal gets its own.
    opts.onAutoClose();
    remove("r3", "c");
    expect(toast.success).toHaveBeenLastCalledWith(
      "Moved c to the trash",
      expect.objectContaining({ id: "trash:/code/app" }),
    );
  });
});
