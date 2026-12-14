import type { CloneInfo } from "@/lib/types";
import {
  ageOf,
  type Box,
  bounds,
  centerBox,
  type LabelSpot,
  nearestOn,
  overlaps,
  SANS,
  spotToward,
  textWidth,
} from "./geometry";
import { isFolded as folded, forest } from "./lineage";

/** How far apart clones sit along the ring. */
const SPACING = 46;
/** The base ring's radius (short axis), before it grows to fit. */
const BASE_R = 164;
/** Orbits are ellipses, wider than tall, like the pane they sit in. */
export const STRETCH = 1.6;
/** Where the core's rim is, for edges to start at. */
export const CORE_RADIUS = 78;
/** The repo's name and image, two lines centred under the bulb: their middle, and their box. */
export const REPO_LABEL_Y = 100;
export const REPO_LABEL_BOX = { w: 180, h: 32 };
const PAD = 30;
/** How far out each generation of forks grows past the clone it came off. */
const FORK_STEP = 62;
/** The angle left empty between two groups' clones on the ring. */
const GROUP_GAP = 0.16;
/** A group's region reaches this far inside the ring. */
const REGION_PAD = 34;
/** The height of a group's name, written along its band. */
const GROUP_TEXT_H = 11;
/** The group name's font, for its box. */
export const GROUP_FONT = `600 11px ${SANS}`;

/** Where a label may go: out along the clove's ray, sliding a little along the ring before moving further out. */
function outwardSpots(x: number, y: number, ux: number, uy: number, w: number, h: number) {
  const spots: LabelSpot[] = [];
  for (let step = 0; step < 12; step++) {
    const d = 22 + step * 12;
    for (const slide of [0, 12, -12, 24, -24]) {
      spots.push(spotToward(x + ux * d - uy * slide, y + uy * d + ux * slide, ux, uy, w, h));
    }
  }
  return spots;
}

type Placed = {
  clone: CloneInfo;
  angle: number;
  /** How many images old its golden image is (0: the current one), up to MAX_AGE. */
  ring: number;
  /** The clone it was forked from, when that is drawn too. */
  parent: string | null;
  /** Forks of forks out from its root clone. */
  depth: number;
  x: number;
  y: number;
  /** Forks folded into this clove's bulb (0: none). */
  folded: number;
};

/**
 * The map's layout. Radius means lineage only: every clone that isn't a fork
 * sits on one base ring, in a wedge of the circle sized by its shown forks,
 * and its forks grow outward from it, one FORK_STEP per generation of forks,
 * fanned across the wedge so stems never cross. Big lineages fold into their
 * parent clove (a bulb) unless `open`. A clone's image generation shows as
 * the bulb layer its stem roots in, and its skin, not its radius.
 */
export function ringsLayout(
  clones: CloneInfo[],
  newest: number,
  labelOf: (c: CloneInfo) => { w: number; h: number },
  {
    open = new Set<string>(),
    closed = new Set<string>(),
    prev,
  }: {
    /** Lineages opened or closed by hand (see ui.setBulbs). */
    open?: ReadonlySet<string>;
    closed?: ReadonlySet<string>;
    /** Last layout's label spots, relative to their cloves: kept when still free, so labels don't hop. */
    prev?: ReadonlyMap<string, LabelSpot>;
  } = {},
) {
  const ageOfClone = (c: CloneInfo) => ageOf(newest, c.golden_generation);
  const f = forest(clones);
  const isFolded = (c: CloneInfo) => folded(f, c.name, open, closed);
  const shown = (c: CloneInfo) => (isFolded(c) ? [] : (f.kids.get(c.name) ?? []));
  const leaves = (c: CloneInfo): number => {
    const k = shown(c);
    return k.length ? k.reduce((n, x) => n + leaves(x), 0) : 1;
  };
  // Lineage roots on the base ring, by image age, newest first. With groups,
  // each group's roots sit together (groups by name, then the ungrouped).
  const grouped = clones.some((c) => c.group);
  const rank = (c: CloneInfo) => (c.group ? 0 : 1);
  const roots = clones
    .filter(f.isRoot)
    .sort(
      (a, b) =>
        rank(a) - rank(b) ||
        (a.group ?? "").localeCompare(b.group ?? "") ||
        ageOfClone(a) - ageOfClone(b) ||
        b.created_at - a.created_at,
    );
  // Between two neighbours of different groups (the ring wraps round), a gap.
  const breakAfter = roots.map(
    (c, i) => grouped && roots.length > 1 && (c.group ?? null) !== (roots[(i + 1) % roots.length].group ?? null),
  );
  const gaps = breakAfter.filter(Boolean).length;

  // Each root needs SPACING px along the ring (on the short axis, the tighter
  // one), or the room its shown forks take further out. When the circle can't
  // hold that, the ring grows.
  let r = BASE_R;
  const need = (c: CloneInfo, depth: number): number =>
    Math.max(
      SPACING / (r + depth * FORK_STEP),
      shown(c).reduce((n, k) => n + need(k, depth + 1), 0),
    );
  const needed = () => roots.reduce((n, c) => n + need(c, 0), 0) + gaps * GROUP_GAP;
  for (let i = 0; i < 6 && needed() > Math.PI * 2; i++) r *= (needed() / (Math.PI * 2)) * 1.02;
  const spare = Math.max(0, Math.PI * 2 - needed());
  const cx = 0;
  const cy = 0;
  const at = (angle: number, out: number) => ({
    x: cx + Math.cos(angle) * (r * STRETCH + out),
    y: cy + Math.sin(angle) * (r + out),
  });
  const placed: Placed[] = [];
  /** Clones folded away, and the clove whose bulb holds them. */
  const hiddenInto = new Map<string, string>();
  const hide = (c: CloneInfo, into: string) => {
    for (const k of f.kids.get(c.name) ?? []) {
      hiddenInto.set(k.name, into);
      hide(k, into);
    }
  };
  // Each root owns a wedge sized by its shown leaves and sits mid-wedge; its
  // forks fan out across the wedge, one FORK_STEP further out per generation.
  // A group's clones keep close: the spare room goes mostly between groups.
  const weight = (c: CloneInfo) => (c.group ? 0.3 : 1) * leaves(c);
  const totalWeight = roots.reduce((n, c) => n + weight(c), 0) + gaps;
  const place = (c: CloneInfo, a0: number, w: number, depth: number, parent: string | null) => {
    const angle = a0 + w / 2;
    const folded = isFolded(c) ? f.descendants(c.name) : 0;
    if (folded) hide(c, c.name);
    placed.push({ clone: c, angle, ring: ageOfClone(c), parent, depth, folded, ...at(angle, depth * FORK_STEP) });
    const kids = shown(c);
    if (!kids.length) return;
    const needs = kids.map((k) => need(k, depth + 1));
    const total = needs.reduce((n, x) => n + x, 0);
    // Forks keep near their parent: a wide wedge isn't all theirs.
    const span = Math.min(w, total * 1.6);
    const extra = span - total;
    const kidLeaves = kids.reduce((n, k) => n + leaves(k), 0);
    let cursor = angle - span / 2;
    kids.forEach((k, i) => {
      const kw = needs[i] + (extra * leaves(k)) / kidLeaves;
      place(k, cursor, kw, depth + 1, c.name);
      cursor += kw;
    });
  };
  const gapShare = gaps ? spare / totalWeight : 0;
  // The wrap-round gap is split between the start and the end of the ring.
  let cursor = -Math.PI / 2 + (breakAfter[roots.length - 1] ? (GROUP_GAP + gapShare) / 2 : 0);
  roots.forEach((c, i) => {
    const w = need(c, 0) + (spare * weight(c)) / (totalWeight || 1);
    place(c, cursor, w, 0, null);
    cursor += w;
    if (breakAfter[i] && i < roots.length - 1) cursor += GROUP_GAP + gapShare;
  });
  /** Lineages that fold into a bulb, open or not. */
  const bulbs = new Map<string, { forks: number; open: boolean }>();
  for (const c of clones)
    if (!hiddenInto.has(c.name) && f.descendants(c.name) > 0)
      bulbs.set(c.name, { forks: f.descendants(c.name), open: !isFolded(c) });
  /** The image's generations, as layers in the bulb: the current one (the rim) and each older one in use. */
  const layers = [...new Set([0, ...clones.map(ageOfClone)])]
    .sort((a, b) => a - b)
    .map((age) => {
      const gens = [...new Set(clones.filter((c) => ageOfClone(c) === age).map((c) => c.golden_generation))];
      if (!gens.length) gens.push(newest - age);
      return { age, generations: gens.sort((a, b) => b - a) };
    });
  const rings = [{ ring: 0, r }];
  const outer = r;

  // Each group's region: a band along the ring over its cloves (forks
  // included), and its name written along the band's outer edge, upright on
  // either half of the ring.
  const rootOf = new Map<string, string>();
  for (const n of placed) rootOf.set(n.clone.name, n.parent ? (rootOf.get(n.parent) ?? n.parent) : n.clone.name);
  const placedBy = new Map(placed.map((n) => [n.clone.name, n]));
  const groupOfRoot = (n: Placed) => placedBy.get(rootOf.get(n.clone.name) ?? "")?.clone.group ?? null;
  const groupNames = [...new Set(roots.map((c) => c.group).filter((g): g is string => !!g))];
  /** How fast a point moves along the ring per radian, at that angle and offset. */
  const speed = (a: number, out: number) => Math.hypot(Math.sin(a) * (r * STRETCH + out), Math.cos(a) * (r + out));
  /** A point's ring angle and offset, roughly (the inverse of `at`), its angle near `near`. */
  const polar = (x: number, y: number, near: number) => {
    let a = Math.atan2(y * STRETCH, x);
    while (a - near > Math.PI) a -= Math.PI * 2;
    while (near - a > Math.PI) a += Math.PI * 2;
    const base = at(a, 0);
    return { a, out: Math.hypot(x, y) - Math.hypot(base.x, base.y) };
  };
  const corners = (b: Box) => [
    [b.x, b.y],
    [b.x + b.w, b.y],
    [b.x, b.y + b.h],
    [b.x + b.w, b.y + b.h],
  ];
  const arcPoints = (out: number, from: number, to: number, step = 0.03) => {
    const n = Math.max(2, Math.ceil(Math.abs(to - from) / step));
    return Array.from({ length: n + 1 }, (_, i) => at(from + ((to - from) * i) / n, out));
  };
  const pre = groupNames.map((name) => {
    const members = placed.filter((n) => groupOfRoot(n) === name);
    const angles = members.map((n) => n.angle);
    const mid = (Math.min(...angles) + Math.max(...angles)) / 2;
    // Every clone in it, folded forks included.
    const count = clones.filter((c) => c.group === name).length;
    const pts = members.flatMap((n) => corners(centerBox(n.x, n.y, 52)).map(([x, y]) => polar(x, y, mid)));
    const inner = Math.min(-REGION_PAD, ...pts.map((p) => p.out - 6));
    const outer = Math.max(...pts.map((p) => p.out + 6));
    // The name runs clockwise on the top half and anticlockwise on the bottom
    // half, so it never reads upside down; its baseline sits just outside the
    // band on top, a line further out below, so the letters stay outside.
    const top = Math.sin(mid) <= 0.05;
    const textOut = top ? outer + 5 : outer + 5 + GROUP_TEXT_H;
    const textW = Math.ceil(textWidth(`● ${name} · ${count}`, GROUP_FONT)) + 4;
    const half = textW / 2 / speed(mid, textOut);
    const t0 = mid - half;
    const t1 = mid + half;
    // The middle of the letters, for the hit and hover stroke: outward from the
    // baseline on top, inward below (the text runs the other way there).
    const midOut = top ? textOut + GROUP_TEXT_H * 0.36 : textOut - GROUP_TEXT_H * 0.36;
    // Clone labels keep off the name.
    const textBoxes = arcPoints(top ? textOut + GROUP_TEXT_H / 2 : textOut - GROUP_TEXT_H / 2, t0, t1, 0.04).map((q) =>
      centerBox(q.x, q.y, 14),
    );
    const a0 = Math.min(Math.min(...pts.map((p) => p.a)), t0 - 4 / r) - 6 / r;
    const a1 = Math.max(Math.max(...pts.map((p) => p.a)), t1 + 4 / r) + 6 / r;
    return { name, count, members, mid, inner, outer, a0, a1, t0, t1, textOut, midOut, top, textBoxes, textW };
  });

  // Every label hugs its own clove: outward first, then either side along
  // the ring, then inward, clear of other cloves, labels, edges and stems.
  // A clove with forks showing keeps its name on the side away from them.
  // Only when nothing near is free does a label move out, on a short dotted
  // leader that crosses no stem or clove.
  const byName = new Map(placed.map((n) => [n.clone.name, n]));
  const lines: Box[] = placed.flatMap((n) => {
    const p = n.parent ? byName.get(n.parent) : undefined;
    const g = p ? stemGeom(p.x, p.y, n.x, n.y) : edgeGeom(cx, cy, n.x, n.y, n.ring);
    return g ? quadBoxes(g) : [];
  });
  const cloves = placed.map((n) => centerBox(n.x, n.y, n.folded ? 50 : 34));
  const obstacles: Box[] = [
    centerBox(cx, cy, 150),
    ...pre.flatMap((g) => g.textBoxes),
    // The repo's name and image, under the bulb.
    centerBox(cx, cy + REPO_LABEL_Y, REPO_LABEL_BOX.w, REPO_LABEL_BOX.h),
    // A bulb's huddle of cloves and its count sit beside the clove.
    ...cloves,
    ...lines,
    // A lineage's fold badge sits beside its clove, across the ray.
    ...placed
      .filter((n) => bulbs.has(n.clone.name))
      .map((n) => centerBox(n.x - Math.sin(n.angle) * 24, n.y + Math.cos(n.angle) * 24, 26, 18)),
  ];
  // Covering a clove is far worse than crossing a line.
  const cost = (b: Box, own: Box) =>
    cloves.reduce((n, o) => n + (o !== own && overlaps(b, o) ? 20 : 0), 0) +
    obstacles.reduce((n, o) => n + (overlaps(b, o) ? 1 : 0), 0);
  const nodes = placed.map((n) => {
    const len = Math.hypot(n.x - cx, n.y - cy) || 1;
    const ux = (n.x - cx) / len;
    const uy = (n.y - cy) / len;
    const size = labelOf(n.clone);
    // Outward, then round both sides to inward; away from its forks first.
    const turn = (a: number): [number, number] => [
      ux * Math.cos(a) - uy * Math.sin(a),
      ux * Math.sin(a) + uy * Math.cos(a),
    ];
    let dirs: [number, number][] = [0, 0.8, -0.8, Math.PI / 2, -Math.PI / 2, 2.3, -2.3, Math.PI].map(turn);
    const kids = placed.filter((k) => k.parent === n.clone.name);
    if (kids.length) {
      const kx = kids.reduce((a, k) => a + (k.x - n.x) / (Math.hypot(k.x - n.x, k.y - n.y) || 1), 0);
      const ky = kids.reduce((a, k) => a + (k.y - n.y) / (Math.hypot(k.x - n.x, k.y - n.y) || 1), 0);
      dirs = dirs
        .map((d, i) => ({ d, i, toward: d[0] * kx + d[1] * ky }))
        .sort((a, b) => a.toward - b.toward || a.i - b.i)
        .filter((x) => x.toward < kids.length * 0.6)
        .map((x) => x.d);
    }
    const own = cloves[placed.indexOf(n)];
    const near = dirs.flatMap(([dx, dy]) =>
      [21, 28, 36].flatMap((d) =>
        [0, 7, -7, 14, -14, 21, -21].map((slide) =>
          spotToward(n.x + dx * d - dy * slide, n.y + dy * d + dx * slide, dx, dy, size.w, size.h),
        ),
      ),
    );
    // Its own clove doesn't count against it: the spots already sit clear of it.
    const others = obstacles.filter((o) => o !== own);
    const free = (b: Box) => !others.some((o) => overlaps(b, o));
    // Where it was last time, if that's still clear: labels stay put when they can.
    const before = prev?.get(n.clone.name);
    const kept = before && { ...before, x: n.x + before.x, y: n.y + before.y, w: size.w, h: size.h };
    let label = kept && free(kept) && near.some((b) => b.align === kept.align) ? kept : near.find(free);
    let leader: readonly [number, number, number, number] | null = null;
    if (!label) {
      // Last resort: out along the ray, at most 70px, on a leader that crosses nothing.
      for (const spot of outwardSpots(n.x, n.y, ux, uy, size.w, size.h).filter((b) => {
        const e = nearestOn(b, n.x, n.y);
        return Math.hypot(e.x - n.x, e.y - n.y) <= 70;
      })) {
        if (!free(spot)) continue;
        const e = nearestOn(spot, n.x, n.y);
        const sx = n.x + ux * 17;
        const sy = n.y + uy * 17;
        const steps = Math.max(2, Math.ceil(Math.hypot(e.x - sx, e.y - sy) / 6));
        const crosses = Array.from({ length: steps + 1 }, (_, k) =>
          centerBox(sx + ((e.x - sx) * k) / steps, sy + ((e.y - sy) * k) / steps, 3),
        ).some((b) => [...lines, ...cloves].some((o) => o !== own && overlaps(b, o, 0)));
        if (crosses) continue;
        label = spot;
        leader = [sx, sy, e.x, e.y];
        break;
      }
    }
    // Nothing clean: the near spot with the fewest overlaps, still beside its clove.
    label ??= near.reduce((best, b) => (cost(b, own) < cost(best, own) ? b : best), near[0]);
    obstacles.push(label);
    return { ...n, label, leader };
  });

  const regions = pre.map((g) => {
    const shape: BandShape = {
      a0: g.a0,
      a1: g.a1,
      inner: g.inner,
      outer: g.outer,
      t0: g.t0,
      t1: g.t1,
      textOut: g.textOut,
      midOut: g.midOut,
      top: g.top,
    };
    return { name: g.name, count: g.count, shape, outline: bandPaths(shape, cx, cy, r).points, textW: g.textW };
  });

  // The world hugs the rings and their labels, so the map stays centred.
  const box = bounds([
    ...obstacles,
    centerBox(cx, cy, outer * STRETCH * 2, outer * 2),
    ...regions.flatMap((g) => g.outline.map((p) => centerBox(p.x, p.y, 4))),
  ]);
  const ox = PAD - box.x0;
  const oy = PAD - box.y0;
  const shift = <T extends { x: number; y: number }>(p: T): T => ({ ...p, x: p.x + ox, y: p.y + oy });
  return {
    kind: "rings" as const,
    nodes: nodes.map((n) => ({
      ...shift(n),
      /** A fork filed apart from its top clone's group, drawn with it: its own group (null: none). */
      apart: n.depth > 0 && (n.clone.group ?? null) !== groupOfRoot(n) ? (n.clone.group ?? null) : undefined,
      label: shift(n.label),
      leader: n.leader && ([n.leader[0] + ox, n.leader[1] + oy, n.leader[2] + ox, n.leader[3] + oy] as const),
    })),
    rings,
    layers,
    hiddenInto,
    bulbs,
    groups: regions.map((g) => {
      const paths = bandPaths(g.shape, cx + ox, cy + oy, r);
      return {
        name: g.name,
        count: g.count,
        shape: g.shape,
        d: paths.d,
        text: paths.text,
        hit: paths.hit,
        outline: g.outline.map(shift),
        textW: g.textW,
      };
    }),
    width: box.x1 - box.x0 + PAD * 2,
    height: box.y1 - box.y0 + PAD * 2,
    cx: cx + ox,
    cy: cy + oy,
  };
}

export type RingsLayout = ReturnType<typeof ringsLayout>;
export type RingNode = RingsLayout["nodes"][number];

/** A fork's stem from its parent clove: the image edges' gentle sweep, trimmed clear of both cloves. */
export function stemGeom(px: number, py: number, x: number, y: number): Quad {
  const dx = x - px;
  const dy = y - py;
  const len = Math.hypot(dx, dy) || 1;
  const ux = dx / len;
  const uy = dy / len;
  const trim = Math.min(18, len / 3);
  const bend = Math.min(10, len / 7);
  const mx = (px + x) / 2 - uy * bend;
  const my = (py + y) / 2 + ux * bend;
  return [px + ux * trim, py + uy * trim, mx, my, x - ux * trim, y - uy * trim];
}
export const stemPath = (px: number, py: number, x: number, y: number) => quadPath(stemGeom(px, py, x, y));

/** A clone's edge from the image's rim, with a slight sweep so edges read as growth rather than spokes. */
export function edgeGeom(cx: number, cy: number, x: number, y: number, ring: number): Quad | null {
  const dx = x - cx;
  const dy = y - cy;
  const len = Math.hypot(dx, dy);
  // Still inside the core: nothing to draw yet.
  if (len < CORE_RADIUS + 18) return null;
  const ux = dx / len;
  const uy = dy / len;
  const bend = 8 + ring * 5;
  const mid = (CORE_RADIUS + len - 18) / 2;
  return [
    cx + ux * CORE_RADIUS,
    cy + uy * CORE_RADIUS,
    cx + ux * mid - uy * bend,
    cy + uy * mid + ux * bend,
    x - ux * 18,
    y - uy * 18,
  ];
}

/** A quadratic curve: start, control, end. */
export type Quad = readonly [number, number, number, number, number, number];
export const quadPath = ([x0, y0, qx, qy, x1, y1]: Quad) => `M ${x0} ${y0} Q ${qx} ${qy} ${x1} ${y1}`;
/** Small boxes along a curve, every few pixels, so labels can steer clear of it. */
function quadBoxes([x0, y0, qx, qy, x1, y1]: Quad, every = 8): Box[] {
  const n = Math.max(2, Math.ceil(Math.hypot(x1 - x0, y1 - y0) / every));
  return Array.from({ length: n + 1 }, (_, i) => {
    const t = i / n;
    const a = (1 - t) ** 2;
    const b = 2 * (1 - t) * t;
    const c = t * t;
    return centerBox(a * x0 + b * qx + c * x1, a * y0 + b * qy + c * y1, 6);
  });
}

/** A group's band and name, in ring terms: angles and offsets from the base ring. */
export type BandShape = {
  a0: number;
  a1: number;
  inner: number;
  outer: number;
  /** The name's angular span, its baseline's offset, and the middle of its letters. */
  t0: number;
  t1: number;
  textOut: number;
  midOut: number;
  /** On the top half: the name runs clockwise. */
  top: boolean;
};

/**
 * A band's paths around a centre and ring radius: the region, the name's
 * baseline (for `<textPath>`) and its hit stroke. The map redraws them every
 * frame from springs, so the band moves with its cloves.
 */
export function bandPaths(b: BandShape, cx: number, cy: number, r: number) {
  const at = (a: number, out: number) => ({
    x: cx + Math.cos(a) * (r * STRETCH + out),
    y: cy + Math.sin(a) * (r + out),
  });
  const speed = (a: number, out: number) => Math.hypot(Math.sin(a) * (r * STRETCH + out), Math.cos(a) * (r + out)) || 1;
  const arc = (out: number, from: number, to: number, step = 0.04) => {
    const n = Math.max(2, Math.min(240, Math.ceil(Math.abs(to - from) / step)));
    return Array.from({ length: n + 1 }, (_, i) => at(from + ((to - from) * i) / n, out));
  };
  const { a0, a1, inner, outer } = b;
  // Arcs along the ring, straight ends along the rays, corners rounded by a
  // curve through each corner point (smaller while the band is thin).
  const R = Math.max(0, Math.min(14, (outer - inner) / 3, ((a1 - a0) * speed((a0 + a1) / 2, outer)) / 3));
  const da = (a: number, out: number) => R / speed(a, out);
  const top = arc(outer, a0 + da(a0, outer), a1 - da(a1, outer));
  const bottom = arc(inner, a1 - da(a1, inner), a0 + da(a0, inner));
  const c1 = at(a1, outer);
  const c1e = at(a1, outer - R);
  const e1 = at(a1, inner + R);
  const c2 = at(a1, inner);
  const c3 = at(a0, inner);
  const c3e = at(a0, inner + R);
  const e2 = at(a0, outer - R);
  const c4 = at(a0, outer);
  const p = (q: { x: number; y: number }) => `${q.x.toFixed(1)} ${q.y.toFixed(1)}`;
  const d = [
    `M ${p(top[0])}`,
    ...top.slice(1).map((q) => `L ${p(q)}`),
    `Q ${p(c1)} ${p(c1e)}`,
    `L ${p(e1)}`,
    `Q ${p(c2)} ${p(bottom[0])}`,
    ...bottom.slice(1).map((q) => `L ${p(q)}`),
    `Q ${p(c3)} ${p(c3e)}`,
    `L ${p(e2)}`,
    `Q ${p(c4)} ${p(top[0])}`,
    "Z",
  ].join(" ");
  const textPts = b.top ? arc(b.textOut, b.t0, b.t1, 0.01) : arc(b.textOut, b.t1, b.t0, 0.01);
  const hitPts = arc(b.midOut, b.t0, b.t1, 0.01);
  return {
    d,
    text: `M ${textPts.map(p).join(" L ")}`,
    hit: `M ${hitPts.map(p).join(" L ")}`,
    points: [...top, ...bottom, c1, c2, c3, c4, ...textPts],
  };
}
