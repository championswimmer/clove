import { useNavigate } from "@tanstack/react-router";
import {
  Code,
  CopyPlus,
  FoldVertical,
  type LucideIcon,
  MoreHorizontal,
  RefreshCw,
  Settings,
  SquareTerminal,
  Undo,
  UnfoldVertical,
} from "lucide-react";
import { type CSSProperties, type KeyboardEvent, useEffect, useLayoutEffect, useRef, useState } from "react";
import { useCloneActions } from "@/hooks/use-clone-actions";
import { type CloneAction, type CloneActionId, pick } from "@/lib/clone-actions";
import { startOp } from "@/lib/ops";
import { APP_LABELS, usePrefs } from "@/lib/prefs";
import { openIn, useGroupColors, useSessions } from "@/lib/queries";
import type { CloneInfo, RepoStatus } from "@/lib/types";
import { setBulbs, setUi } from "@/lib/ui";

/**
 * `tone` is the action's colour, a CSS colour (usually a palette token).
 * `more` actions sit on the ring's second page, behind a "More" slot.
 */
export type RadialAction = {
  label: string;
  icon: LucideIcon;
  tone: string;
  run: () => void;
  disabled?: boolean;
  more?: boolean;
  /** Keeps the ring open: the page flips. */
  stay?: boolean;
};

const TONE = {
  open: "var(--tone-blue)",
  terminal: "var(--tone-violet)",
  changes: "var(--amber)",
  grow: "var(--bottle)",
  disk: "var(--tone-teal)",
  remove: "var(--rose)",
  time: "var(--sage)",
  agents: "var(--tone-teal)",
  neutral: "var(--muted-foreground)",
};

/** Where each of a clone's actions sits on the ring: its first page, or behind "More". */
const RING: { id: CloneActionId | "bulb"; tone: string; more?: boolean }[] = [
  { id: "diff", tone: TONE.changes },
  { id: "open-terminal", tone: TONE.terminal },
  { id: "open-editor", tone: TONE.open },
  { id: "sessions", tone: TONE.agents },
  { id: "group", tone: TONE.neutral },
  { id: "fork", tone: TONE.grow },
  { id: "checkpoint", tone: TONE.time, more: true },
  { id: "rewind", tone: TONE.time, more: true },
  { id: "bulb", tone: TONE.grow, more: true },
  { id: "continue-update", tone: TONE.grow },
  { id: "update", tone: TONE.grow },
  { id: "rename", tone: TONE.neutral, more: true },
  { id: "remove", tone: TONE.remove, more: true },
  { id: "mount", tone: TONE.disk, more: true },
];

/** A clone's actions on the ring, from the shared list, with the ring's longer labels. */
export function useRingActions(
  c: CloneInfo,
  root: string,
  /** Its folded (or unfolded) forks on the map, in bulb mode. */
  bulb?: { forks: number; open: boolean },
): RadialAction[] {
  const shared = useCloneActions(root, c);
  const colors = useGroupColors(root);
  const links = useSessions(root).data?.[c.name] ?? [];
  const n = c.checkpoints ?? 0;
  const label = (a: CloneAction) => {
    if (a.id === "sessions" && links.length)
      return links.length === 1
        ? `${links[0].source_label}: ${clip(links[0].title, 40)}`
        : `Agent sessions (${links.length})`;
    if (a.id === "rewind") return `Rewind… (${n} checkpoint${n === 1 ? "" : "s"})`;
    if (a.id === "fork") return "Fork (or ⌥-drag the clove)";
    if (a.id === "group") return c.group ? `Move to group (g) · in ${c.group}` : "Move to group (g)";
    return a.label;
  };
  return RING.flatMap(({ id, tone, more }): RadialAction[] => {
    if (id === "bulb")
      return bulb
        ? [
            {
              label: bulb.open ? "Hide forks" : `Show forks (${bulb.forks})`,
              icon: bulb.open ? FoldVertical : UnfoldVertical,
              tone,
              run: () => setBulbs(root, [c.name], !bulb.open),
              more,
            },
          ]
        : [];
    const a = pick(shared, id);
    // Its group's colour, when it has one.
    const own = id === "group" && c.group ? (colors.get(c.group) ?? tone) : tone;
    return a ? [{ label: label(a), icon: a.icon, tone: own, run: a.run, disabled: !a.enabled, more }] : [];
  });
}

/** The golden image's main actions: make a clone, refresh, and the repo itself. */
export function useImageActions(status: RepoStatus, refreshing: boolean): RadialAction[] {
  const prefs = usePrefs();
  const navigate = useNavigate();
  return [
    { label: "New clone…", icon: CopyPlus, tone: TONE.grow, run: () => setUi({ newClone: { root: status.root } }) },
    {
      label: refreshing ? "Refreshing…" : "Refresh image",
      icon: RefreshCw,
      tone: TONE.disk,
      run: () => void startOp({ kind: "refresh", root: status.root }),
      disabled: refreshing || !status.golden,
    },
    {
      label: `Open repo in ${APP_LABELS[prefs.editor]}`,
      icon: Code,
      tone: TONE.open,
      run: () => void openIn(status.root, prefs.editor),
    },
    {
      label: `Open repo in ${APP_LABELS[prefs.terminal]}`,
      icon: SquareTerminal,
      tone: TONE.terminal,
      run: () => void openIn(status.root, prefs.terminal),
    },
    {
      label: "Repo settings",
      icon: Settings,
      tone: TONE.neutral,
      run: () => void navigate({ to: "/settings", search: { repo: status.id } }),
    },
  ];
}

const clip = (text: string, max: number) => (text.length > max ? `${text.slice(0, max - 1)}…` : text);

/** How long the ring takes to go. */
const CLOSE_MS = 180;

/**
 * Actions in a ring around a node. Drawn over the map in screen space, so it
 * keeps its size at any zoom; `x`/`y` are viewport pixels and `hole` the radius
 * left clear for the node itself.
 */
export function RadialMenu({
  title,
  actions: all,
  x,
  y,
  hole,
  keyboard,
  onClose,
  closing,
  onClosed,
  showTitle = true,
}: {
  title: string;
  actions: RadialAction[];
  x: number;
  y: number;
  hole: number;
  /** Opened from the keyboard: focus moves into the ring. */
  keyboard: boolean;
  onClose: (refocus: boolean) => void;
  /** Animate out, then call onClosed. */
  closing: boolean;
  onClosed: () => void;
  /**
   * Draw the title above the ring. Off for a clone: its own map label rises
   * into that place instead (scene.setLift), so nothing is swapped.
   */
  showTitle?: boolean;
}) {
  const [hint, setHint] = useState<string | null>(null);
  const items = useRef<(HTMLButtonElement | null)[]>([]);
  // Two pages when there are rare actions: the main one ends with "More",
  // the second with "Back". Switching redraws the ring, so it animates in.
  const [page, setPage] = useState<0 | 1>(0);
  const flip = useRef(false);
  const rare = all.filter((a) => a.more);
  const actions: RadialAction[] = !rare.length
    ? all
    : page === 0
      ? [
          ...all.filter((a) => !a.more),
          { label: "More…", icon: MoreHorizontal, tone: TONE.neutral, run: () => setPage(1), stay: true },
        ]
      : [...rare, { label: "Back", icon: Undo, tone: TONE.neutral, run: () => setPage(0), stay: true }];

  // Closing: the ring, its buttons and pills fade and shrink away, then the
  // menu is removed. (A clone's label drops back by itself, in CSS.)
  const root = useRef<HTMLDivElement>(null);
  // biome-ignore lint/correctness/useExhaustiveDependencies: runs when closing starts.
  useLayoutEffect(() => {
    if (!closing) return;
    const el = root.current;
    if (!el || matchMedia("(prefers-reduced-motion: reduce)").matches) return onClosed();
    const animations = [
      ...el.querySelectorAll<HTMLElement>(".map-radial-disc, .map-radial-item, .map-radial-hint"),
    ].map((part) =>
      part.animate([{ opacity: 1 }, { opacity: 0, scale: "0.85" }], {
        duration: CLOSE_MS,
        easing: "cubic-bezier(0.4, 0, 0.6, 1)",
        fill: "forwards",
      }),
    );
    const done = setTimeout(onClosed, CLOSE_MS);
    return () => {
      clearTimeout(done);
      for (const a of animations) a.cancel();
    };
  }, [closing]);
  const reach = hole + 24;
  const outer = reach + 26;

  // From the keyboard, focus the first action that can run, as a menu does;
  // the same after a page flip, since the focused slot went with the old page.
  // biome-ignore lint/correctness/useExhaustiveDependencies: runs on open and on each flip.
  useEffect(() => {
    if (keyboard || flip.current) items.current.find((el) => el && !el.disabled)?.focus({ preventScroll: true });
    flip.current = false;
  }, [keyboard, page]);

  // Opened with the mouse, focus isn't in the ring: Escape still closes it.
  useEffect(() => {
    if (closing) return;
    const onEscape = (event: globalThis.KeyboardEvent) => {
      if (event.key !== "Escape" || event.defaultPrevented) return;
      event.preventDefault();
      onClose(true);
    };
    window.addEventListener("keydown", onEscape);
    return () => window.removeEventListener("keydown", onEscape);
  }, [closing, onClose]);

  const onKeyDown = (event: KeyboardEvent) => {
    if (event.key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      onClose(true);
      return;
    }
    // Arrows walk round the ring, skipping actions that can't run.
    const step = { ArrowRight: 1, ArrowDown: 1, ArrowLeft: -1, ArrowUp: -1 }[event.key];
    if (!step) return;
    event.preventDefault();
    event.stopPropagation();
    const at = items.current.indexOf(document.activeElement as HTMLButtonElement);
    for (let i = 1; i <= actions.length; i++) {
      const next = items.current[(at + step * i + actions.length * 2) % actions.length];
      if (next && !next.disabled) return next.focus({ preventScroll: true });
    }
  };

  return (
    <div
      ref={root}
      role="menu"
      aria-label={`Actions for ${title}`}
      className="map-radial absolute z-20"
      style={
        {
          left: x,
          top: y,
          "--hole": `${hole}px`,
          "--outer": `${outer}px`,
          pointerEvents: closing ? "none" : undefined,
        } as CSSProperties
      }
      onKeyDown={onKeyDown}
      onPointerDown={(event) => event.stopPropagation()}
      onDoubleClick={(event) => event.stopPropagation()}
    >
      <span className="map-radial-disc" aria-hidden="true" />
      {actions.map((action, i) => {
        const angle = -Math.PI / 2 + (i * Math.PI * 2) / actions.length;
        const Icon = action.icon;
        return (
          <button
            key={`${page}:${action.label}`}
            ref={(el) => {
              items.current[i] = el;
            }}
            type="button"
            role="menuitem"
            aria-label={action.label}
            disabled={action.disabled}
            className="map-radial-item flex items-center justify-center rounded-full"
            style={
              {
                "--dx": `${Math.cos(angle) * reach}px`,
                "--dy": `${Math.sin(angle) * reach}px`,
                "--i": i,
                "--tone": action.tone,
              } as CSSProperties
            }
            onPointerEnter={() => setHint(action.label)}
            onPointerLeave={() => setHint(null)}
            onFocus={() => setHint(action.label)}
            onClick={(event) => {
              action.run();
              if (action.stay) {
                // A page flip: the ring stays. Keyboard users keep their place.
                flip.current = event.detail === 0;
                setHint(null);
                return;
              }
              onClose(false);
            }}
          >
            <Icon className="size-4" />
          </button>
        );
      })}
      {showTitle && (
        <span
          className="map-radial-hint map-radial-name absolute whitespace-nowrap rounded-full px-2.5 py-1 text-[12px] font-semibold"
          aria-hidden="true"
        >
          {title}
        </span>
      )}
      {hint && (
        <span
          className="map-radial-hint map-radial-action absolute whitespace-nowrap rounded-full px-2.5 py-1 text-[12px] font-medium"
          aria-hidden="true"
        >
          {hint}
        </span>
      )}
    </div>
  );
}

type Placement = {
  x: number;
  y: number;
  hole: number;
  keyboard: boolean;
  onClose: (refocus: boolean) => void;
  closing: boolean;
  onClosed: () => void;
};

export function CloneRadialMenu({
  clone,
  root,
  bulb,
  ...place
}: { clone: CloneInfo; root: string; bulb?: { forks: number; open: boolean } } & Placement) {
  return <RadialMenu title={clone.name} actions={useRingActions(clone, root, bulb)} showTitle={false} {...place} />;
}

export function ImageRadialMenu({
  status,
  refreshing,
  refreshStep,
  ...place
}: { status: RepoStatus; refreshing: boolean; refreshStep?: string | null } & Placement) {
  const title = refreshing
    ? `Bulb (golden image) · refreshing${refreshStep ? ` · ${refreshStep}` : ""}`
    : status.golden
      ? `Bulb (golden image) · gen ${status.golden.generation}`
      : "Bulb (golden image)";
  return <RadialMenu title={title} actions={useImageActions(status, refreshing)} {...place} />;
}
