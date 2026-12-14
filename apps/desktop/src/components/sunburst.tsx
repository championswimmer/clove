import type { ReactNode } from "react";
import { annulus } from "@/lib/disk";
import { cn } from "@/lib/utils";

/** One arc. Children share the parent's angle in proportion to their values. */
export type Arc = {
  key: string;
  value: number;
  color: string;
  label: string;
  /** What hovering it highlights elsewhere (a table row). Defaults to `key`. */
  group?: string;
  hatched?: boolean;
  /** Still loading: it breathes. */
  pulse?: boolean;
  onClick?: () => void;
  /** Which ring it sits on; defaults to the one after its parent's. */
  ring?: number;
  children?: Arc[];
};

const TAU = Math.PI * 2;
/** Gap between neighbouring arcs and rings, px. */
const GAP = 2;

type Placed = { arc: Arc; ring: number; a0: number; a1: number };

function place(arcs: Arc[], a0: number, a1: number, ring: number, total: number, out: Placed[]) {
  const span = a1 - a0;
  let at = a0;
  for (const arc of arcs) {
    const w = total > 0 ? (span * Math.max(0, arc.value)) / total : 0;
    const r = arc.ring ?? ring;
    if (w > 1e-4) {
      out.push({ arc, ring: r, a0: at, a1: at + w });
      // Children on one ring share the parent's angle; another ring starts over.
      const byRing = new Map<number, Arc[]>();
      for (const ch of arc.children ?? []) {
        const k = ch.ring ?? r + 1;
        byRing.set(k, [...(byRing.get(k) ?? []), ch]);
      }
      for (const [k, kids] of byRing) {
        const sum = kids.reduce((n, ch) => n + Math.max(0, ch.value), 0);
        place(kids, at, at + w, k, Math.max(arc.value, sum), out);
      }
    }
    at += w;
  }
}

/**
 * Rings by depth, arcs sized by value, in SVG. The centre shows `center`;
 * hovering an arc reports it, so the caller can show its details there.
 */
export function Sunburst({
  arcs,
  total,
  rings,
  hole,
  active,
  hovered,
  onHover,
  center,
  label = true,
  labelRings = Number.POSITIVE_INFINITY,
  box,
  outlined,
}: {
  arcs: Arc[];
  total: number;
  /** Width of each ring, inside out. */
  rings: number[];
  /** Radius of the centre disc. */
  hole: number;
  /** A group to keep lit while the others dim. */
  active?: string | null;
  hovered?: string | null;
  onHover: (arc: Arc | null) => void;
  center: ReactNode;
  /** Names along the widest arcs of the first `labelRings` rings. */
  label?: boolean;
  labelRings?: number;
  /** Keeps this outer size whatever the rings, so switching views doesn't move the page. */
  box?: number;
  /** An arc drawn with an outline: the one whose details are open. */
  outlined?: string | null;
}) {
  const edges: [number, number][] = [];
  let r = hole;
  for (const w of rings) {
    edges.push([r + GAP, r + GAP + w]);
    r += GAP + w;
  }
  const size = Math.max(box ?? 0, Math.ceil(r * 2 + 8));
  const c = size / 2;
  const placed: Placed[] = [];
  place(
    arcs,
    0,
    TAU,
    0,
    Math.max(
      total,
      arcs.reduce((n, a) => n + Math.max(0, a.value), 0),
    ),
    placed,
  );
  const lit = (p: Placed) => !active || (p.arc.group ?? p.arc.key) === active;

  return (
    <div className="relative shrink-0" style={{ width: size, height: size }}>
      <svg
        width={size}
        height={size}
        viewBox={`0 0 ${size} ${size}`}
        className="block"
        role="img"
        aria-label="Disk usage by ring"
        onMouseLeave={() => onHover(null)}
      >
        <defs>
          <pattern id="du-hatch" width="7" height="7" patternUnits="userSpaceOnUse" patternTransform="rotate(45)">
            <rect width="3.5" height="7" fill="var(--card)" opacity="0.38" />
          </pattern>
        </defs>
        {placed.map((p) => {
          const e = edges[p.ring];
          if (!e) return null;
          const mid = (e[0] + e[1]) / 2;
          // The gap is a fixed width, so its angle shrinks outwards.
          const pad = Math.min((p.a1 - p.a0) / 3, GAP / 2 / mid);
          const grow = hovered === p.arc.key ? 3 : 0;
          const d = annulus(c, c, e[0], e[1] + grow, p.a0 + pad, p.a1 - pad);
          return (
            <g
              key={`${p.ring}:${p.arc.key}`}
              className={cn(
                "transition-opacity duration-150",
                !lit(p) && "opacity-40",
                p.arc.pulse && "animate-pulse-soft",
                p.arc.onClick && "cursor-pointer",
              )}
              onMouseEnter={() => onHover(p.arc)}
              onClick={p.arc.onClick}
            >
              <path
                d={d}
                fill={p.arc.color}
                fillRule="evenodd"
                stroke={outlined === p.arc.key ? "var(--foreground)" : undefined}
                strokeWidth={outlined === p.arc.key ? 1.5 : undefined}
              />
              {p.arc.hatched && <path d={d} fill="url(#du-hatch)" pointerEvents="none" />}
            </g>
          );
        })}
        {label &&
          placed.map((p) => {
            const e = p.ring < labelRings ? edges[p.ring] : undefined;
            if (!e) return null;
            const [r0, r1] = e;
            const rm = (r0 + r1) / 2;
            const room = (p.a1 - p.a0) * rm - 10;
            const chars = Math.floor(room / 6.4);
            if (chars < 4 || r1 - r0 < 16) return null;
            const text = p.arc.label.length > chars ? `${p.arc.label.slice(0, chars - 1)}…` : p.arc.label;
            const a = (p.a0 + p.a1) / 2;
            const x = c + rm * Math.sin(a);
            const y = c - rm * Math.cos(a);
            let deg = (a * 180) / Math.PI;
            if (deg > 90 && deg < 270) deg += 180;
            return (
              <text
                key={`l:${p.arc.key}`}
                x={x}
                y={y}
                transform={`rotate(${deg} ${x} ${y})`}
                textAnchor="middle"
                dominantBaseline="central"
                pointerEvents="none"
                className={cn("fill-[var(--du-ink)] text-[10.5px] font-semibold", !lit(p) && "opacity-40")}
              >
                {text}
              </text>
            );
          })}
      </svg>
      <div
        className="pointer-events-none absolute flex flex-col items-center justify-center rounded-full text-center"
        style={{ left: c - hole, top: c - hole, width: hole * 2, height: hole * 2 }}
      >
        {center}
      </div>
    </div>
  );
}
