// biome-ignore-all lint/a11y/noSvgWithoutTitle: no tooltips on the map; its parts carry their own accessible names.
// biome-ignore-all lint/a11y/useSemanticElements: SVG has no <button> or <fieldset>; these groups take the roles.
// biome-ignore-all lint/a11y/noInteractiveElementToNoninteractiveRole: an SVG <g> is not interactive; biome reads it as one.
// The map as one SVG scene on one clock. React renders what is on the map and
// how it looks (classes, text); every position, size and fade is written by
// the scene's frame loop (scene.ts) straight into attributes, so stems,
// cloves, labels and badges always move together.

import { Activity, GitPullRequest } from "lucide-react";
import { type CSSProperties, useId, useLayoutEffect, useMemo, useRef, useState, useSyncExternalStore } from "react";
import { CLOVE_PATH } from "@/components/glyph";
import { ProcessesBrief } from "@/components/processes";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip";
import { attentionText } from "@/lib/attention";
import { MOD } from "@/lib/platform";
import { cn } from "@/lib/utils";
import { BULB_R, BulbArt, type BulbShape, bulbShape, contourPath, contourRadius, rimPath } from "./bulb";
import { frameWriter, INVITE_ANGLE, INVITE_REST, INVITE_UX, INVITE_UY, type Parts, reducedMotion } from "./frame";
import {
  BULB_GEN_Y,
  BULB_NAME_Y,
  cloneState,
  cloveLength,
  LABEL_NAME_Y,
  LABEL_STATE_Y,
  MAX_AGE,
  PR_ICON_W,
  SANS,
  type StatePart,
  textWidth,
} from "./geometry";
import { type BandShape, bandPaths, REPO_LABEL_Y, type RingNode, type RingsLayout } from "./layout";
import { forkPullOn, isDimmed, type MapCtx, menuTrigger, pullOn, skinClasses } from "./nodes";
import { PrIcon } from "./pr-icon";
import type { BandState, Scene } from "./scene";

/** A layout node, with its label and leader as offsets from the clove. */
export type SceneNode = RingNode & {
  rel: { x: number; y: number };
  leaderRel: readonly [number, number, number, number] | null;
};
export type MapScene = Scene<SceneNode>;

const SYMBOL = 17;

/** Feeds a layout to the scene, and draws the scene. */
export function SceneView({
  layout,
  ctx,
  scene,
  groupColors,
  onGroupMenu,
  marked,
}: {
  layout: RingsLayout;
  ctx: MapCtx;
  scene: MapScene;
  /** Each group's colour, as a hex. */
  groupColors?: ReadonlyMap<string, string>;
  /** Clones picked for a bulk action (marquee, Shift-click): ringed. */
  marked?: ReadonlySet<string>;
  /** A group's name clicked: its menu at the pointer; its dot: the colours. */
  onGroupMenu?: (name: string, at: { x: number; y: number }, what: "menu" | "color") => void;
}) {
  // Targets: where everything should be; the scene eases there.
  useLayoutEffect(() => {
    const targets = layout.nodes.map((n) => {
      const data: SceneNode = {
        ...n,
        rel: { x: n.label.x - n.x, y: n.label.y - n.y },
        leaderRel: n.leader && [n.leader[0] - n.x, n.leader[1] - n.y, n.leader[2] - n.x, n.leader[3] - n.y],
      };
      return { id: n.clone.name, x: n.x, y: n.y, rel: data.rel, parent: n.parent, data };
    });
    // A rename keeps the clone's creation time: same clove, new name.
    scene.carryRenames(targets, (a, b) => a.clone.created_at === b.clone.created_at);
    const first = scene.nodes.size === 0 && scene.bands.size === 0;
    scene.setTargets(
      { x: layout.cx, y: layout.cy },
      layout.rings.map((r) => ({ id: `ring-${r.ring}`, r: r.r })),
      targets,
      (id) => layout.hiddenInto.get(id),
    );
    scene.setBands(
      layout.groups.map((g) => ({ id: g.name, name: g.name, count: g.count, shape: g.shape })),
      first,
    );
  }, [layout, scene]);
  useLayoutEffect(() => scene.setPeeling(ctx.peeling), [ctx.peeling, scene]);
  useLayoutEffect(() => scene.setBreathing(ctx.refreshing), [ctx.refreshing, scene]);
  // A new generation: its rims shift in. A failed refresh: its skin fades out.
  const lastGen = useRef(ctx.newest);
  useLayoutEffect(() => {
    if (ctx.newest > lastGen.current && !reducedMotion()) {
      scene.shiftAt = performance.now();
      scene.kick();
    }
    lastGen.current = ctx.newest;
  }, [ctx.newest, scene]);
  useLayoutEffect(() => {
    if (!ctx.refreshFailed) return;
    scene.failAt = performance.now();
    scene.kick();
  }, [ctx.refreshFailed, scene]);

  const members = useSyncExternalStore(scene.subscribe, scene.members);
  const bands = useSyncExternalStore(scene.subscribe, scene.bandMembers);
  const bandEls = useRef(new Map<string, BandEls>());
  const bandEl = (id: string) => {
    let e = bandEls.current.get(id);
    if (!e) {
      e = {};
      bandEls.current.set(id, e);
    }
    return e;
  };
  const writeBands = useMemo(() => bandWriter(scene, bandEls.current), [scene]);
  useLayoutEffect(() => scene.onFrame(writeBands), [scene, writeBands]);
  // New bands get their shape before they're painted.
  useLayoutEffect(() => writeBands());
  const parts = useRef(new Map<string, Parts>());
  const part = (id: string) => {
    let p = parts.current.get(id);
    if (!p) {
      p = {};
      parts.current.set(id, p);
    }
    return p;
  };
  const coreRef = useRef<SVGGElement>(null);
  /** The bulb's drawing: it breathes while the image refreshes. */
  const breathRef = useRef<SVGGElement>(null);
  /** The skin forming round the bulb during a refresh, and the label's animated dots. */
  const formingRef = useRef<SVGPathElement>(null);
  const formingLength = useRef(0);
  const dotsRef = useRef<SVGTSpanElement>(null);
  const inviteRef = useRef<SVGGElement>(null);
  const nudgeRef = useRef<SVGGElement>(null);
  /** The bulb's shape, for older clones' roots to reach their contour. */
  const shapeNow = useMemo(() => bulbShape(bulbSeed(ctx.repoName)), [ctx.repoName]);
  const shape = useRef(shapeNow);
  shape.current = shapeNow;
  const ghostRef = useRef<SVGGElement>(null);
  const ghostStem = useRef<SVGPathElement>(null);
  const columnRef = useRef<SVGGElement>(null);
  /** The generation under the pointer (or focused): it and its clones' stems light up. */
  const [hoverAge, setHoverAge] = useState<number | null>(null);
  /** The clove hovered (else picked): its generation's tag shows at its root. */
  const cloveTagRef = useRef<SVGGElement>(null);
  const cloveFocus = useMemo(() => {
    const name = ctx.hovered ?? ctx.picked;
    let n = name ? layout.nodes.find((x) => x.clone.name === name) : undefined;
    if (!n) return null;
    const age = n.ring;
    // A fork roots through its lineage: the tag goes to its top-level clone's root.
    while (n?.parent) {
      const up: typeof n | undefined = layout.nodes.find((x) => x.clone.name === n?.parent);
      if (!up) break;
      n = up;
    }
    return { id: n.clone.name, age };
  }, [layout, ctx.hovered, ctx.picked]);
  const cloveFocusRef = useRef(cloveFocus);
  cloveFocusRef.current = cloveFocus;

  // The one writer: every frame, everything from the springs.
  const write = useMemo(
    () =>
      frameWriter(scene, {
        core: coreRef,
        breath: breathRef,
        column: columnRef,
        forming: formingRef,
        formingLength,
        dots: dotsRef,
        invite: inviteRef,
        nudge: nudgeRef,
        cloveTag: cloveTagRef,
        cloveFocus: cloveFocusRef,
        shape,
        ghost: ghostRef,
        ghostStem,
        parts,
      }),
    [scene],
  );
  useLayoutEffect(() => scene.onFrame(write), [scene, write]);
  // New elements get their place before they're painted.
  useLayoutEffect(() => write(performance.now()));

  // The live pull first: the scene hears of it only after this render.
  // An image but no clones (and nothing being pulled): invite the first pull.
  const inviting = members.length === 0 && ctx.current !== undefined && !ctx.pull;
  scene.inviting = inviting;
  const ghost = ctx.pull && (ctx.pull.target.kind === "image" || ctx.pull.fork) ? ctx.pull : scene.ghost.pull;
  const byName = new Map(members.map((m) => [m.id, m]));
  return (
    <svg className="map-scene absolute top-0 left-0 overflow-visible" width={layout.width} height={layout.height}>
      {/* Every band, then every name: a band never covers another group's name. */}
      {(["band", "label"] as const).flatMap((part) =>
        bands.map((b) => (
          <GroupRegion
            key={`group-${part}-${b.id}`}
            part={part}
            band={b}
            color={groupColors?.get(b.name) ?? "var(--bottle)"}
            onMenu={onGroupMenu}
            els={bandEl(b.id)}
          />
        )),
      )}
      <g>
        {members.map((m) => (
          <path
            key={`edge-${m.id}`}
            data-for={m.id}
            ref={(el) => {
              part(m.id).edge = el;
            }}
            fill="none"
            style={{ "--strain": pullOn(ctx, m.id)?.strain ?? 0 } as CSSProperties}
            className={cn(
              "map-edge",
              m.data.parent && byName.has(m.data.parent) && "map-stem",
              pullOn(ctx, m.id) && "map-edge-strained",
              pullOn(ctx, m.id)?.torn && "map-edge-torn",
              m.data.ring > 0 && "map-edge-old",
              (ctx.picked === m.id || ctx.hovered === m.id || hoverAge === m.data.ring) && "map-edge-active",
              isDimmed(ctx, m.data.clone.golden_generation, m.id) && "map-dim",
            )}
          />
        ))}
        {members.map(
          (m) =>
            m.data.leaderRel && (
              // Dotted, with a dot at the name's end: never read as a stem.
              <g
                key={`leader-${m.id}`}
                ref={(el) => {
                  part(m.id).leader = el;
                }}
                className={cn("map-leader", isDimmed(ctx, m.data.clone.golden_generation, m.id) && "map-dim")}
              >
                <line />
                <circle r={1.6} />
              </g>
            ),
        )}
      </g>
      <Core ctx={ctx} scene={scene} coreRef={coreRef} breathRef={breathRef} formingRef={formingRef} dotsRef={dotsRef} />
      {members.map(
        (m) =>
          !m.data.parent && (
            <g
              key={`root-${m.id}`}
              ref={(el) => {
                part(m.id).root = el;
              }}
              className={cn(
                "map-root",
                hoverAge === m.data.ring && "map-root-lit",
                isDimmed(ctx, m.data.clone.golden_generation, m.id) && "map-dim",
              )}
            >
              {/* It roots on its generation's contour, inside the bulb. */}
              <path
                className={cn(
                  "map-edge",
                  m.data.ring > 0 && "map-edge-old",
                  (ctx.picked === m.id || ctx.hovered === m.id || hoverAge === m.data.ring) && "map-edge-active",
                )}
              />
              <circle r={2} className="map-root-tip" />
            </g>
          ),
      )}
      {ghost && (
        <g>
          <path
            ref={ghostStem}
            fill="none"
            className={cn(
              "map-sprout-edge",
              ghost.target.kind === "clone" && "map-fork-stem",
              ghost.torn && "map-sprout-edge-free",
            )}
          />
          <g
            ref={ghostRef}
            className={cn(
              "map-ghost map-piece map-skin-peeled",
              ghost.fork ? "map-fork-copy" : "map-sprout",
              ghost.torn && "map-ghost-free",
            )}
          >
            <g>
              <circle r={SYMBOL} className="map-ghost-halo" />
              <CloveShape length={30} />
            </g>
            {(ghost.torn || ghost.held) && (
              <text className="map-sprout-hint" y={34} textAnchor="middle">
                {ghost.fork
                  ? ghost.held
                    ? "forking…"
                    : "let go to fork"
                  : ghost.held
                    ? "growing…"
                    : "let go for a new clone"}
              </text>
            )}
          </g>
        </g>
      )}
      {inviting && (
        // No clones yet: a ghost clove peeks out of the bulb, inviting a pull.
        // Only the ghost and its stem nudge (a transform on their group); the
        // caption is placed once, at whole pixels, beside the ghost's rest place.
        <g ref={inviteRef} className="map-invite">
          <g ref={nudgeRef}>
            <path
              className="map-invite-stem"
              d={`M ${INVITE_UX * (BULB_R - 2)} ${INVITE_UY * (BULB_R - 2)} L ${INVITE_UX * (INVITE_REST - 14)} ${INVITE_UY * (INVITE_REST - 14)}`}
            />
            <g
              className="map-invite-clove"
              transform={`translate(${INVITE_UX * INVITE_REST} ${INVITE_UY * INVITE_REST})`}
            >
              <circle r={SYMBOL} className="map-invite-halo" />
              <g transform={`rotate(${(INVITE_ANGLE * 180) / Math.PI + 90})`}>
                <CloveShape length={28} />
              </g>
            </g>
          </g>
          <text
            className="map-invite-caption"
            x={Math.round(INVITE_UX * INVITE_REST + 24)}
            y={Math.round(INVITE_UY * INVITE_REST - 4)}
          >
            <tspan className="map-invite-title">Pull a clove out of the bulb</tspan>
            <tspan x={Math.round(INVITE_UX * INVITE_REST + 24)} dy={15}>
              to make a clone · or press {MOD}N
            </tspan>
          </text>
        </g>
      )}
      {marked &&
        members
          .filter((m) => marked.has(m.id) && !m.leaving)
          .map((m) => <circle key={`mark-${m.id}`} className="map-mark" cx={m.data.x} cy={m.data.y} r={24} />)}
      {members.map((m) => (
        <Clove key={m.id} m={m.data} leaving={!!m.leaving} ctx={ctx} parts={part(m.id)} />
      ))}
      {[...members.filter((m) => m.id !== ctx.hovered), ...members.filter((m) => m.id === ctx.hovered)].map((m) => (
        <Label
          key={`label-${m.id}`}
          m={m.data}
          ctx={ctx}
          leaving={!!m.leaving}
          labelRef={(el) => {
            part(m.id).label = el;
          }}
          apartColor={m.data.apart ? groupColors?.get(m.data.apart) : undefined}
        />
      ))}
      {members.map((m) => {
        const bulb = layout.bulbs.get(m.id);
        if (!bulb || m.leaving || pullOn(ctx, m.id) || forkPullOn(ctx, m.id)) return null;
        return (
          <g
            key={`bulb-${m.id}`}
            ref={(el) => {
              part(m.id).badge = el;
            }}
            role="button"
            tabIndex={0}
            aria-expanded={bulb.open}
            aria-label={bulb.open ? `Fold ${m.id}'s forks` : `Show ${bulb.forks} forks of ${m.id}`}
            className={cn(
              "map-bulb-badge",
              bulb.open && "map-bulb-open",
              isDimmed(ctx, m.data.clone.golden_generation, m.id) && "map-dim",
            )}
            onPointerDown={(e) => e.stopPropagation()}
            onClick={(e) => {
              e.stopPropagation();
              ctx.toggleBulb(m.id);
            }}
            onKeyDown={(e) => {
              if (e.key !== "Enter" && e.key !== " ") return;
              e.preventDefault();
              e.stopPropagation();
              ctx.toggleBulb(m.id);
            }}
          >
            <rect x={-12} y={-8} width={24} height={16} rx={8} />
            <text textAnchor="middle" y={3.5}>
              {bulb.open ? "−" : `+${bulb.forks}`}
            </text>
          </g>
        );
      })}
      {
        <LayerButtons
          layout={layout}
          ctx={ctx}
          shape={shape.current}
          hover={hoverAge}
          cloveAge={cloveFocus?.age ?? null}
          onHover={setHoverAge}
          layersRef={columnRef}
          cloveTagRef={cloveTagRef}
        />
      }
    </svg>
  );
}

/**
 * Checkpoint skins: the clove's outline grown outward by an even gap per layer
 * (2px, then 1.8px more each), scaled separately across and along the clove
 * so the gap is the same at its sides, tip and base.
 */
function skinScales(length: number, n: number): [number, number][] {
  // The clove path spans about 40 units across and 82 along, of 88.
  const w = (length * 40) / 88;
  const h = (length * 82) / 88;
  return Array.from({ length: n }, (_, i) => {
    const d = 2 + i * 1.8;
    return [Number(((w + 2 * d) / w).toFixed(4)), Number(((h + 2 * d) / h).toFixed(4))];
  });
}

/** The clove shape, tip up, `length` long, centred on 0,0. */
function CloveShape({ length }: { length: number }) {
  return (
    <g className="map-piece-svg" transform={`scale(${length / 88}) translate(-50 -48)`}>
      <path className="clove-skin" d={CLOVE_PATH} strokeLinejoin="round" />
      <path className="clove-vein" d="M50 24 C46 44 46 64 50 80" fill="none" />
    </g>
  );
}

/** A pulled clove turns rose as it strains: its halo, inline so no skin rule outranks it. */
function pullTint(strain: number): CSSProperties {
  return {
    fill: `color-mix(in oklch, var(--rose) ${Math.round(strain * 22)}%, var(--bottle-soft))`,
    stroke: `color-mix(in oklch, var(--rose) ${Math.round(strain * 30)}%, transparent)`,
    strokeWidth: 8 + strain * 8,
  };
}

/** A clone on the map: a focusable group centred on its place (the frame loop moves it). */
type Spot = readonly [number, number];

/** How far apart two directions are, in radians (0 to π). */
const turnBetween = (a: number, b: number) => Math.abs(Math.atan2(Math.sin(a - b), Math.cos(a - b)));

/**
 * A clove's badges, round it where neither its label (centre at `lx`, `ly`) nor
 * its stem (coming in opposite `angle`, the way it points) would cover them.
 */
export function badgeSpots(lx: number, ly: number, angle: number): { inUse: Spot; attention: Spot; count: Spot } {
  const avoid = [Math.atan2(ly, lx), angle + Math.PI];
  const clear = (a: number) => Math.min(...avoid.map((v) => turnBetween(a, v)));
  const picked: number[] = [];
  for (const a of Array.from({ length: 24 }, (_, i) => (i * Math.PI) / 12).sort((a, b) => clear(b) - clear(a))) {
    if (picked.every((p) => turnBetween(a, p) >= Math.PI / 3)) picked.push(a);
    if (picked.length === 3) break;
  }
  // The clove is long along `angle` and narrow across it: further out at its ends.
  const at = (a: number, extra = 0): Spot => {
    const along = Math.cos(a - angle);
    const r = Math.hypot(25 * along, 19 * Math.sin(a - angle)) + extra;
    return [Math.round(Math.cos(a) * r), Math.round(Math.sin(a) * r)];
  };
  return { inUse: at(picked[0]), attention: at(picked[1]), count: at(picked[2], 3) };
}

function Clove({ m, leaving, ctx, parts }: { m: SceneNode; leaving: boolean; ctx: MapCtx; parts: Parts }) {
  const c = m.clone;
  const pr = ctx.prOf(c.name);
  const pull = pullOn(ctx, c.name);
  const warning = !!(c.failed_steps.length || c.issue || c.operation);
  const count = c.checkpoints ?? 0;
  const length = Math.max(26, Math.min(32, cloveLength(c)));
  const badges = badgeSpots(m.rel.x + m.label.w / 2, m.rel.y + m.label.h / 2, m.angle);
  return (
    <g
      ref={(el) => {
        parts.g = el;
      }}
      role="button"
      tabIndex={leaving ? -1 : 0}
      aria-hidden={leaving || undefined}
      aria-label={`Clone ${c.name}`}
      aria-pressed={ctx.picked === c.name}
      {...menuTrigger(ctx, { kind: "clone", name: c.name }, () => ctx.select({ kind: "clone", name: c.name }))}
      onPointerDown={(event) => !leaving && ctx.startPull({ kind: "clone", name: c.name }, event)}
      onPointerEnter={() => ctx.setHovered(() => c.name)}
      onFocus={() => ctx.setHovered(() => c.name)}
      onBlur={() => ctx.setHovered((h) => (h === c.name ? null : h))}
      onPointerLeave={() => ctx.setHovered((h) => (h === c.name ? null : h))}
      style={leaving ? { pointerEvents: "none" } : undefined}
      className={cn(
        "map-clone map-node",
        ctx.picked === c.name && "map-node-selected",
        ctx.menuFor === c.name && "map-menu-open",
        pull && "map-pulling",
        pull?.torn && "map-pull-torn",
        isDimmed(ctx, c.golden_generation, c.name) && "map-dim",
        !c.mounted && "map-clone-unmounted",
        warning && "map-clone-warning",
        // Roots: an older image shows as a drier skin, one step per image.
        m.ring > 0 && `map-age map-age-${Math.min(m.ring, MAX_AGE)}`,
        skinClasses(c, pr),
        ctx.peeling.has(c.name) && "map-peeling",
        forkPullOn(ctx, c.name) && "map-forking",
      )}
    >
      <circle r={SYMBOL + 5} className="map-focus-ring" />
      {m.folded > 0 && !leaving && (
        // Small cloves huddled behind it: its folded forks. +x is outward.
        <g
          className="map-bulb-huddle"
          ref={(el) => {
            parts.huddle = el;
          }}
        >
          {(
            [
              [-0.6, 13],
              [0.6, 13],
              [0, 18],
            ] as const
          ).map(([side, out]) => (
            <g key={`${side}-${out}`} transform={`translate(${out} ${side * 11}) rotate(${90 + side * 25})`}>
              <CloveShape length={16} />
            </g>
          ))}
        </g>
      )}
      <circle r={SYMBOL} className="map-clone-halo" style={pull ? pullTint(pull.strain) : undefined} />
      {c.mounted && ctx.inUse(c.name).length > 0 && (
        // Something runs in it: a small live dot at its shoulder.
        <Tooltip>
          <TooltipTrigger asChild>
            <g
              className="map-in-use"
              transform={`translate(${badges.inUse[0]} ${badges.inUse[1]})`}
              onPointerDown={(e) => e.stopPropagation()}
              onClick={(e) => {
                e.stopPropagation();
                ctx.showProcesses(c.name);
              }}
            >
              <circle r={6.5} />
              <Activity x={-4} y={-4} width={8} height={8} strokeWidth={2.75} />
            </g>
          </TooltipTrigger>
          <TooltipContent className="p-2">
            <ProcessesBrief procs={ctx.inUse(c.name)} />
          </TooltipContent>
        </Tooltip>
      )}
      {attentionText(pr) && (
        // Its PR needs attention: a rose badge at the other shoulder.
        <Tooltip>
          <TooltipTrigger asChild>
            <g
              className="map-attention"
              transform={`translate(${badges.attention[0]} ${badges.attention[1]})`}
              aria-label={attentionText(pr) ?? undefined}
            >
              <circle r={6.5} />
              <GitPullRequest x={-4} y={-4} width={8} height={8} strokeWidth={2.75} />
            </g>
          </TooltipTrigger>
          <TooltipContent className="max-w-72 p-2 text-[12px]">{attentionText(pr)}</TooltipContent>
        </Tooltip>
      )}
      {count > 3 && (
        <g className="map-skin-count" transform={`translate(${badges.count[0]} ${badges.count[1]})`}>
          <rect x={-8} y={-6.5} width={16} height={13} rx={6.5} />
          <text textAnchor="middle" y={3}>
            {count}
          </text>
        </g>
      )}
      <g
        ref={(el) => {
          parts.rot = el;
        }}
      >
        {/* Checkpoints: papery skins following the clove's own outline, turned with it. */}
        <g
          className="map-skins"
          ref={(el) => {
            parts.skins = el;
          }}
        >
          {skinScales(length, Math.min(3, count)).map(([sx, sy], i) => (
            <g
              key={`${sx}-${sy}`}
              className="map-skin-layer"
              data-sx={sx}
              data-sy={sy}
              transform={`scale(${sx} ${sy})`}
              style={{ "--layer": i } as CSSProperties}
            >
              <path
                d={CLOVE_PATH}
                transform={`scale(${length / 88}) translate(-50 -48)`}
                vectorEffect="non-scaling-stroke"
              />
            </g>
          ))}
        </g>
        {/* Size follows the clone's own data, kept inside the 34px target. */}
        <CloveShape length={length} />
      </g>
    </g>
  );
}

/** A name, cut to fit with an ellipsis. */
function fit(text: string, width: number, font: string) {
  if (textWidth(text, font) <= width) return text;
  let s = text;
  while (s.length > 1 && textWidth(`${s}…`, font) > width) s = s.slice(0, -1);
  return `${s}…`;
}

/** A clone's name and state line, at its layout spot; the frame loop keeps it on its clove. */
function Label({
  m,
  ctx,
  leaving,
  labelRef,
  apartColor,
}: {
  m: SceneNode;
  ctx: MapCtx;
  leaving: boolean;
  labelRef: (el: SVGGElement | null) => void;
  /** A fork filed apart from its parent's group: that group's colour. */
  apartColor?: string;
}) {
  const c = m.clone;
  const { w, align } = m.label;
  const lifted = ctx.menuFor === c.name;
  // Lifted over its menu, it centres above the ring.
  const anchor = lifted ? "center" : align;
  const nameFont = `500 12px ${SANS}`;
  // Cut to fit; while its clove is hovered or focused, the full name shows in place (over its neighbours).
  const expanded = ctx.hovered === c.name;
  const name = expanded ? c.name : fit(c.name, w - 12, nameFont);
  const nameW = textWidth(name, nameFont) + 12;
  const parts = cloneState(c, ctx.prOf(c.name));
  const stateText = (p: StatePart) => `${p.arrow === "up" ? "↑" : p.arrow === "down" ? "↓" : ""}${p.text}`;
  const stateFont = `10.5px ${SANS}`;
  const partW = (p: StatePart) => textWidth(stateText(p), stateFont) + (p.pr ? PR_ICON_W : 0);
  const lineW = parts.reduce((n, p) => n + partW(p), 0) + 8 * Math.max(0, parts.length - 1);
  const stateW = lineW + 12;
  const x = (bw: number) => (anchor === "left" ? 0 : anchor === "right" ? w - bw : (w - bw) / 2);
  const textAnchor = anchor === "left" ? "start" : anchor === "right" ? "end" : "middle";
  // Both lines share one anchor and x, 6px inside their pills, so their text edges line up.
  const tx = anchor === "left" ? 6 : anchor === "right" ? w - 6 : w / 2;
  // The state line is laid out from its left end, so its PR icon can sit inside it.
  const lineX = anchor === "left" ? tx : anchor === "right" ? tx - lineW : tx - lineW / 2;
  return (
    <g
      ref={labelRef}
      data-for={c.name}
      className={cn(
        "map-label",
        ctx.picked === c.name && "map-node-selected",
        lifted && "map-menu-open",
        isDimmed(ctx, c.golden_generation, c.name) && "map-dim",
        pullOn(ctx, c.name)?.torn && "map-pull-torn",
        leaving && "map-leaving",
        expanded && name !== fit(c.name, w - 12, nameFont) && "map-label-expanded",
      )}
    >
      <rect className="map-clone-name-bg" x={x(nameW)} y={0} width={nameW} height={15} rx={4} />
      <text className="map-clone-name" x={tx} y={LABEL_NAME_Y} textAnchor={textAnchor}>
        {name}
      </text>
      {m.apart !== undefined && (
        // A fork filed apart from its parent's group: a dot in its own group's colour (hollow: none).
        <circle
          className={cn("map-apart-dot", m.apart === null && "map-apart-none")}
          cx={anchor === "right" ? x(nameW) - 5 : x(nameW) + nameW + 5}
          cy={7.5}
          r={3.5}
          style={apartColor ? { fill: apartColor } : undefined}
        >
          <title>{m.apart ? `In ${m.apart}` : "In no group"}</title>
        </circle>
      )}
      <g className="map-clone-state">
        <rect className="map-clone-state-bg" x={x(stateW)} y={LABEL_STATE_Y - 8} width={stateW} height={11.5} />
        <text x={lineX} y={LABEL_STATE_Y}>
          {parts.map((p, i) => (
            <tspan
              key={`${p.text}-${p.arrow ?? ""}`}
              dx={(i ? 8 : 0) + (p.pr ? PR_ICON_W : 0)}
              className={p.tone ? `map-tone-${p.tone}` : undefined}
            >
              {stateText(p)}
            </tspan>
          ))}
        </text>
        {parts.map((p, i) =>
          p.pr ? (
            <PrIcon
              key="pr"
              state={p.pr}
              className={cn("map-state-pr", p.tone && `map-state-pr-${p.tone}`)}
              x={lineX + parts.slice(0, i).reduce((n, q) => n + partW(q) + 8, 0)}
              y={LABEL_STATE_Y - 8}
              width={8.5}
              height={8.5}
              strokeWidth={2.5}
            />
          ) : null,
        )}
      </g>
    </g>
  );
}

/** A repo's own bulb: the drawing is seeded by its name, so it stays the same across refreshes. */
export const bulbSeed = (name: string) => [...name].reduce((h, ch) => (h * 31 + ch.charCodeAt(0)) >>> 0, 7);

/**
 * The golden image as a garlic bulb seen from below, in line art (map/bulb.tsx),
 * with the repo's name and image on a small pill under its rim.
 */
function Core({
  ctx,
  scene,
  coreRef,
  breathRef,
  formingRef,
  dotsRef,
}: {
  ctx: MapCtx;
  scene: MapScene;
  coreRef: React.RefObject<SVGGElement | null>;
  breathRef: React.RefObject<SVGGElement | null>;
  formingRef: React.RefObject<SVGPathElement | null>;
  dotsRef: React.RefObject<SVGTSpanElement | null>;
}) {
  const selected = ctx.imageGeneration === ctx.current;
  const base = ctx.base.replace(/^[^/]+\//, "");
  // A quiet "behind" note when the image lags its base.
  const gen = `gen ${ctx.newest}${base ? ` · ${base}` : ""}${ctx.behind ? ` · ${ctx.behind} behind` : ""}`;
  return (
    <g
      ref={coreRef}
      role="button"
      tabIndex={0}
      aria-label={`Bulb (golden image), generation ${ctx.newest}`}
      aria-pressed={selected}
      className={cn(
        "map-image map-node",
        selected && "map-node-selected",
        ctx.pull?.target.kind === "image" && "map-image-pulled",
        ctx.refreshing && "map-bulb-refreshing",
      )}
      onPointerDown={(event) => ctx.current !== undefined && ctx.startPull({ kind: "image" }, event)}
      onPointerEnter={() => {
        scene.bulbHover = true;
        scene.kick();
      }}
      onPointerLeave={() => {
        scene.bulbHover = false;
      }}
      {...menuTrigger(
        ctx,
        { kind: "image" },
        () => ctx.current !== undefined && ctx.select({ kind: "image", generation: ctx.current }),
      )}
    >
      <BulbArt seed={bulbSeed(ctx.repoName)} deepest={ctx.deepestAge} breathRef={breathRef} />
      {/* A new skin forming just outside the rim while the image refreshes (drawn round by the frame loop). */}
      <path
        ref={formingRef}
        d={rimPath(bulbSeed(ctx.repoName))}
        transform="scale(1.08)"
        vectorEffect="non-scaling-stroke"
        className={cn("map-bulb-forming", ctx.refreshFailed && "map-bulb-forming-failed")}
      />
      {/* The repo and its image, two lines under the bulb; a halo of the page colour keeps stems from cutting through. */}
      <g
        className={cn("map-bulb-label", ctx.menuFor === "image" && "map-bulb-label-hidden")}
        transform={`translate(0 ${REPO_LABEL_Y})`}
      >
        <text className="map-bulb-name" y={BULB_NAME_Y} textAnchor="middle">
          {ctx.repoName}
        </text>
        <text className="map-bulb-gen" y={BULB_GEN_Y} textAnchor="middle">
          {ctx.refreshing ? (
            <>
              refreshing{ctx.refreshStep ? ` · ${ctx.refreshStep}` : ""}
              <tspan ref={dotsRef} />
            </>
          ) : ctx.refreshFailed ? (
            <tspan className="map-bulb-failed">refresh failed</tspan>
          ) : (
            gen
          )}
        </text>
      </g>
    </g>
  );
}

/** A generation's short tag: "12", or "≤11" for the oldest group. */
const genTag = (l: { age: number; generations: number[] }) =>
  l.age === MAX_AGE && l.generations.length > 1 ? `≤${l.generations[0]}` : `${l.generations[0]}`;

/**
 * The image's generations as buttons, pinned to the bulb by the
 * frame loop. The current one is the rim; older ones are contours inside it,
 * deeper and dashed. A generation's number shows only while it's lit: hovered
 * or focused, picked, or the generation of the clove hovered or picked (then
 * at that clove's root, see cloveTagRef).
 */
function LayerButtons({
  layout,
  ctx,
  shape,
  hover,
  cloveAge,
  onHover,
  layersRef,
  cloveTagRef,
}: {
  layout: RingsLayout;
  ctx: MapCtx;
  shape: BulbShape;
  hover: number | null;
  cloveAge: number | null;
  onHover: (age: number | null) => void;
  layersRef: React.RefObject<SVGGElement | null>;
  cloveTagRef: React.RefObject<SVGGElement | null>;
}) {
  const { layers } = layout;
  const paths = useMemo(() => new Map(layers.map((l) => [l.age, contourPath(shape, l.age)])), [layers, shape]);
  const font = `600 9px ${SANS}`;
  const cloveLayer = layers.find((l) => l.age === cloveAge);
  const cloveW = cloveLayer ? textWidth(genTag(cloveLayer), font) + 8 : 0;
  return (
    <>
      <g ref={layersRef} role="group" aria-label="Image generations" className="map-layer-buttons">
        {layers.map((l, i) => {
          const gen = l.generations;
          const full =
            l.age === MAX_AGE && gen.length > 1 ? `gen ${gen[gen.length - 1]}–${gen[0]}` : `gen ${gen.join(", ")}`;
          const picked = ctx.focusAge === l.age;
          const lit = hover === l.age || picked || (hover === null && cloveAge === l.age);
          const pick = () => ctx.select({ kind: "image", generation: l.age === 0 ? (ctx.current ?? gen[0]) : gen[0] });
          // Its tag near the top of its contour, spread so neighbours' don't stack.
          const a = -Math.PI / 2 - 0.3 + i * 0.3;
          const r = contourRadius(shape, l.age, a);
          const short = genTag(l);
          const w = textWidth(short, font) + 8;
          return (
            <g
              key={l.age}
              data-age={l.age}
              role="button"
              tabIndex={0}
              aria-pressed={picked}
              aria-label={l.age === 0 ? `Clones from the current image, ${full}` : `Clones from older image, ${full}`}
              className={cn(
                "map-layer-button",
                l.age === 0 ? "map-layer-rim" : "map-layer-old",
                lit && "map-layer-lit",
                picked && "map-node-selected",
              )}
              onPointerDown={(e) => e.stopPropagation()}
              onPointerEnter={() => onHover(l.age)}
              onPointerLeave={() => onHover(null)}
              onFocus={() => onHover(l.age)}
              onBlur={() => onHover(null)}
              onClick={(e) => {
                e.stopPropagation();
                pick();
              }}
              onKeyDown={(e) => {
                if (e.key !== "Enter" && e.key !== " ") return;
                e.preventDefault();
                e.stopPropagation();
                pick();
              }}
            >
              <path d={paths.get(l.age)} className="map-bulb-contour-hit" />
              <path d={paths.get(l.age)} className="map-bulb-contour" />
              {(hover === l.age || picked) && (
                <g className="map-layer-tag" transform={`translate(${Math.cos(a) * r} ${Math.sin(a) * r})`}>
                  <rect x={-w / 2} y={-6.5} width={w} height={13} rx={6.5} />
                  <text y={3.2} textAnchor="middle">
                    {short}
                  </text>
                </g>
              )}
            </g>
          );
        })}
      </g>
      {/* The hovered or picked clove's generation, at its root on the contour. */}
      {cloveLayer && hover === null && ctx.focusAge === null && (
        <g ref={cloveTagRef} className="map-layer-tag map-layer-tag-clove">
          <rect x={-cloveW / 2} y={-6.5} width={cloveW} height={13} rx={6.5} />
          <text y={3.2} textAnchor="middle">
            {genTag(cloveLayer)}
          </text>
        </g>
      )}
    </>
  );
}

/**
 * A group's region behind its cloves, and its name written along the band's
 * outer edge: the dot picks its colour, the rest opens the group's menu.
 */
function GroupRegion({
  part,
  band: g,
  color,
  onMenu,
  els,
}: {
  part: "band" | "label";
  band: BandState;
  color: string;
  onMenu?: (name: string, at: { x: number; y: number }, what: "menu" | "color") => void;
  /** Where the frame writer finds this band's elements. */
  els: BandEls;
}) {
  const id = useId();
  const open = (e: { clientX: number; clientY: number; stopPropagation: () => void }, what: "menu" | "color") => {
    e.stopPropagation();
    onMenu?.(g.name, { x: e.clientX, y: e.clientY }, what);
  };
  // Geometry and opacity come from the frame writer (bandWriter), every frame.
  if (part === "band")
    return (
      <g
        className="map-group"
        style={{ "--group": color } as CSSProperties}
        ref={(el) => {
          els.bandG = el;
        }}
      >
        {/* A click on the band opens the group's menu (repo-graph finds it under
            the pointer: the camera captures the pointer on empty canvas). */}
        <path
          ref={(el) => {
            els.region = el;
          }}
          className="map-group-region"
          data-group={g.leaving ? undefined : g.name}
        />
      </g>
    );
  return (
    <g
      className="map-group"
      style={{ "--group": color, pointerEvents: g.leaving ? "none" : undefined } as CSSProperties}
      ref={(el) => {
        els.labelG = el;
      }}
    >
      <g
        role="button"
        tabIndex={g.leaving ? -1 : 0}
        aria-label={`Group ${g.name}, ${g.count} clone${g.count === 1 ? "" : "s"}`}
        className="map-group-label"
        onClick={(e) => open(e, "menu")}
        // A press would focus the label, and the map pans to a focused node
        // near its edge: the release then lands elsewhere and the click is lost.
        onMouseDown={(e) => e.preventDefault()}
        onKeyDown={(e) => {
          if (e.key !== "Enter" && e.key !== " ") return;
          e.preventDefault();
          e.stopPropagation();
          const r = e.currentTarget.getBoundingClientRect();
          onMenu?.(g.name, { x: r.left, y: r.bottom }, "menu");
        }}
      >
        <path
          id={id}
          fill="none"
          ref={(el) => {
            els.text = el;
          }}
        />
        {/* Along the letters' middle, so the hover pill curves with them. */}
        <path
          className="map-group-hit"
          ref={(el) => {
            els.hit = el;
          }}
        />
        <text className="map-group-name">
          <textPath href={`#${id}`}>
            <tspan
              className="map-group-dot"
              onClick={(e) => open(e, "color")}
              aria-label={`${g.name}'s colour`}
              role="button"
            >
              ●
            </tspan>{" "}
            {g.name}
            <tspan className="map-group-count"> · {g.count}</tspan>
          </textPath>
        </text>
      </g>
    </g>
  );
}

/** A band's elements, for the frame writer. */
type BandEls = {
  bandG?: SVGGElement | null;
  region?: SVGPathElement | null;
  labelG?: SVGGElement | null;
  text?: SVGPathElement | null;
  hit?: SVGPathElement | null;
};

/** Draws every band from its springs, around the core's and the ring's animated place. */
function bandWriter(scene: MapScene, els: Map<string, BandEls>) {
  return () => {
    const ring = scene.rings.get("ring-0")?.v;
    if (ring === undefined) return;
    const cx = scene.core.x.v;
    const cy = scene.core.y.v;
    for (const b of scene.bands.values()) {
      const e = els.get(b.id);
      if (!e) continue;
      const s = b.springs;
      const shape: BandShape = {
        a0: s.a0.v,
        a1: Math.max(s.a1.v, s.a0.v),
        inner: s.inner.v,
        outer: Math.max(s.outer.v, s.inner.v),
        t0: s.t0.v,
        t1: Math.max(s.t1.v, s.t0.v),
        textOut: s.textOut.v,
        midOut: s.midOut.v,
        top: b.top,
      };
      const p = bandPaths(shape, cx, cy, ring);
      const o = Math.max(0, Math.min(1, b.o.v)).toFixed(3);
      e.region?.setAttribute("d", p.d);
      e.text?.setAttribute("d", p.text);
      e.hit?.setAttribute("d", p.hit);
      e.bandG?.setAttribute("opacity", o);
      e.labelG?.setAttribute("opacity", o);
    }
  };
}
