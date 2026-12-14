import { describe, expect, it } from "vitest";
import { annulus, squarify } from "./disk";

describe("squarify", () => {
  const box = { x: 0, y: 0, w: 400, h: 200 };

  it("fills the box with areas in proportion to the values", () => {
    const values = [15, 3.7, 2.2, 1.9, 0.3, 1.1];
    const rects = squarify(values, box);
    const total = values.reduce((a, v) => a + v, 0);
    rects.forEach((r, i) => {
      expect(r.w * r.h).toBeCloseTo((values[i] / total) * box.w * box.h, 6);
      expect(r.x).toBeGreaterThanOrEqual(0);
      expect(r.y).toBeGreaterThanOrEqual(0);
      expect(r.x + r.w).toBeLessThanOrEqual(box.w + 1e-6);
      expect(r.y + r.h).toBeLessThanOrEqual(box.h + 1e-6);
    });
  });

  it("gives zero and negative values an empty rectangle", () => {
    const rects = squarify([0, 5, -1], box);
    expect(rects[0].w * rects[0].h).toBe(0);
    expect(rects[2].w * rects[2].h).toBe(0);
    expect(rects[1]).toEqual(box);
  });

  it("returns empty rectangles when there is nothing to lay out", () => {
    expect(squarify([0, 0], box).every((r) => r.w === 0)).toBe(true);
  });
});

describe("annulus", () => {
  it("draws a quarter ring from 12 to 3 o'clock", () => {
    expect(annulus(100, 100, 50, 80, 0, Math.PI / 2)).toBe(
      "M 100.00 20.00 A 80 80 0 0 1 180.00 100.00 L 150.00 100.00 A 50 50 0 0 0 100.00 50.00 Z",
    );
  });

  it("uses the large arc flag past half a turn", () => {
    expect(annulus(0, 0, 10, 20, 0, Math.PI * 1.5)).toContain("A 20 20 0 1 1");
  });

  it("draws a full turn as two closed circles", () => {
    expect(annulus(0, 0, 10, 20, 0, Math.PI * 2).match(/Z/g)).toHaveLength(2);
  });
});
