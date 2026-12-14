import { describe, expect, it } from "vitest";
import type { CloneInfo } from "@/lib/types";
import { clone } from "@/test/fixtures";
import { overlaps } from "./geometry";
import { ringsLayout, STRETCH } from "./layout";

const label = () => ({ w: 90, h: 28 });
const many = (n: number, over: (i: number) => Partial<CloneInfo> = () => ({})) =>
  Array.from({ length: n }, (_, i) => clone(`c${i}`, { created_at: i, ...over(i) }));

describe("ringsLayout", () => {
  it("places every clone once, with finite coordinates", () => {
    const clones = many(8);
    const l = ringsLayout(clones, 1, label);
    expect(l.nodes.map((n) => n.clone.name).sort()).toEqual(clones.map((c) => c.name).sort());
    for (const n of l.nodes) {
      expect(Number.isFinite(n.x) && Number.isFinite(n.y)).toBe(true);
      expect(Number.isFinite(n.label.x) && Number.isFinite(n.label.y)).toBe(true);
    }
  });

  it("puts top-level clones on one ellipse round the bulb", () => {
    const l = ringsLayout(many(6), 1, label);
    const r = l.rings[0].r;
    for (const n of l.nodes) {
      const e = ((n.x - l.cx) / (r * STRETCH)) ** 2 + ((n.y - l.cy) / r) ** 2;
      expect(e).toBeCloseTo(1, 5);
    }
  });

  it("grows the ring when the clones don't fit", () => {
    expect(ringsLayout(many(60), 1, label).rings[0].r).toBeGreaterThan(ringsLayout(many(4), 1, label).rings[0].r);
  });

  it("keeps labels off each other when there is room", () => {
    const l = ringsLayout(many(6), 1, label);
    const boxes = l.nodes.map((n) => n.label);
    for (let i = 0; i < boxes.length; i++)
      for (let j = i + 1; j < boxes.length; j++) expect(overlaps(boxes[i], boxes[j], 0)).toBe(false);
  });

  it("sets a fork further out than its parent, stemmed to it", () => {
    const l = ringsLayout([clone("a"), clone("b", { forked_from: "a", created_at: 1 })], 1, label);
    const a = l.nodes.find((n) => n.clone.name === "a")!;
    const b = l.nodes.find((n) => n.clone.name === "b")!;
    expect(b.parent).toBe("a");
    expect(b.depth).toBe(1);
    expect(Math.hypot(b.x - l.cx, b.y - l.cy)).toBeGreaterThan(Math.hypot(a.x - l.cx, a.y - l.cy));
  });

  it("folds a big lineage into its root's bulb, and opens it on request", () => {
    const clones = [clone("a"), ...many(4, () => ({ forked_from: "a" }))];
    const folded = ringsLayout(clones, 1, label);
    expect(folded.nodes.map((n) => n.clone.name)).toEqual(["a"]);
    expect(folded.hiddenInto.get("c0")).toBe("a");
    expect(folded.bulbs.get("a")).toEqual({ forks: 4, open: false });
    const open = ringsLayout(clones, 1, label, { open: new Set(["a"]) });
    expect(open.nodes).toHaveLength(5);
    expect(open.bulbs.get("a")).toEqual({ forks: 4, open: true });
  });

  it("records each image generation in use as a bulb layer", () => {
    const l = ringsLayout(
      many(3, (i) => ({ golden_generation: 5 - i })),
      5,
      label,
    );
    expect(l.layers.map((x) => x.age)).toEqual([0, 1, 2]);
    expect(l.nodes.find((n) => n.clone.name === "c2")?.ring).toBe(2);
  });

  it("keeps a label where it was when that spot is still free", () => {
    const clones = many(3);
    const first = ringsLayout(clones, 1, label);
    const prev = new Map(
      first.nodes.map((n) => [n.clone.name, { ...n.label, x: n.label.x - n.x, y: n.label.y - n.y }]),
    );
    const again = ringsLayout(clones, 1, label, { prev });
    for (const n of again.nodes) {
      const was = first.nodes.find((m) => m.clone.name === n.clone.name)!;
      expect(n.label.x - n.x).toBeCloseTo(was.label.x - was.x);
      expect(n.label.y - n.y).toBeCloseTo(was.label.y - was.y);
    }
  });

  it("keeps a group's clones together, forks with their parent, in one region each", () => {
    const g = (i: number) => (i % 3 === 0 ? { group: "billing" } : i % 3 === 1 ? { group: "auth" } : {});
    const clones = [...many(9, g), clone("kid", { forked_from: "c0", group: "auth" })];
    const l = ringsLayout(clones, 1, label);
    expect(l.groups.map((x) => [x.name, x.count])).toEqual([
      ["auth", 4],
      ["billing", 3],
    ]);
    // Walking the ring, each group's top-level clones come in one run.
    const order = l.nodes
      .filter((n) => !n.parent)
      .sort((a, b) => Math.atan2(a.y - l.cy, a.x - l.cx + 1e-9) - Math.atan2(b.y - l.cy, b.x - l.cx + 1e-9))
      .map((n) => n.clone.group ?? "-");
    const runs = order.filter((x, i) => i === 0 || x !== order[i - 1]);
    expect(new Set(runs).size).toBe(runs.length - (runs[0] === runs[runs.length - 1] ? 1 : 0));
    for (const r of l.groups) {
      for (const p of r.outline) expect(Number.isFinite(p.x) && Number.isFinite(p.y)).toBe(true);
      expect(r.d).not.toContain("NaN");
    }
  });

  it("draws no regions without groups", () => {
    expect(ringsLayout(many(4), 1, label).groups).toEqual([]);
  });

  it("marks a fork filed apart from its parent's group, and keeps it by its parent", () => {
    const clones = [
      clone("a", { group: "x" }),
      clone("b", { forked_from: "a", group: "y" }),
      clone("c", { forked_from: "a", group: "x" }),
      clone("d", { forked_from: "a" }),
    ];
    const l = ringsLayout(clones, 1, label, { open: new Set(["a"]) });
    const by = new Map(l.nodes.map((n) => [n.clone.name, n]));
    expect(by.get("a")?.apart).toBeUndefined();
    expect(by.get("b")?.apart).toBe("y");
    expect(by.get("c")?.apart).toBeUndefined();
    expect(by.get("d")?.apart).toBeNull();
    expect(by.get("b")?.parent).toBe("a");
    expect(l.groups.map((g) => g.name)).toEqual(["x"]);
  });
});
