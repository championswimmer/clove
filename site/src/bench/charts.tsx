// The suite's charts, in HTML and small SVG marks so they prerender and reflow
// to any width without stretching. Positions are percentages on a log axis.
import type { CSSProperties, ReactNode } from "react";
import { MARKS, Mark } from "../brand-icons";
import {
  bytes,
  type Cell,
  done,
  fastestOther,
  OS_LABEL,
  OSES,
  type Os,
  type RepoRun,
  type Shape,
  STYLE,
  seconds,
  times,
  toolById,
  verdict,
} from "./data";

export const delay = (ms: number) => ({ "--d": `${ms}ms` }) as CSSProperties;

/* ---------------------------------------------------------------- marks */

export function Marker({
  shape,
  color,
  size = 12,
}: {
  shape: Shape;
  color: string;
  size?: number;
}) {
  // A ring in the page colour around each mark keeps overlapping marks apart.
  const ring = { stroke: "var(--paper)", strokeWidth: 1.5, paintOrder: "stroke" } as const;
  const body = (() => {
    switch (shape) {
      case "circle":
        return <circle cx="8" cy="8" r="6" fill={color} {...ring} />;
      case "ring":
        return <circle cx="8" cy="8" r="5" fill="var(--paper)" stroke={color} strokeWidth={2.2} />;
      case "square":
        return <rect x="2.6" y="2.6" width="10.8" height="10.8" rx="1.5" fill={color} {...ring} />;
      case "triangle":
        return <path d="M8 1.8 14.4 13.4H1.6Z" fill={color} {...ring} strokeLinejoin="round" />;
      case "down":
        return <path d="M8 14.2 1.6 2.6h12.8Z" fill={color} {...ring} strokeLinejoin="round" />;
      case "diamond":
        return (
          <path d="M8 1.2 14.8 8 8 14.8 1.2 8Z" fill={color} {...ring} strokeLinejoin="round" />
        );
      case "cross":
        return (
          <path
            d="M3.5 3.5l9 9M12.5 3.5l-9 9"
            stroke={color}
            strokeWidth={2.6}
            strokeLinecap="round"
          />
        );
    }
  })();
  return (
    <svg width={size} height={size} viewBox="0 0 16 16" aria-hidden="true" className="shrink-0">
      {body}
    </svg>
  );
}

export function ToolKey({ id, className = "" }: { id: string; className?: string }) {
  const s = STYLE[id];
  return (
    <span className={`inline-flex items-center gap-1.5 whitespace-nowrap ${className}`}>
      <Marker shape={s.shape} color={s.color} size={11} />
      {s.short}
    </span>
  );
}

export function Legend({ ids }: { ids: string[] }) {
  return (
    <ul className="m-0 flex list-none flex-wrap gap-x-4 gap-y-2 p-0 font-mono text-[0.7rem] text-muted">
      {ids.map((id) => (
        <li key={id}>
          <ToolKey id={id} className={id === "clove" ? "text-ink" : ""} />
        </li>
      ))}
    </ul>
  );
}

/** The macOS / Linux switch: labels for the two radios at the top of the page. */
export function OsSwitch({ className = "" }: { className?: string }) {
  return (
    <fieldset className={`os-switch ${className}`}>
      <legend className="sr-only">Platform</legend>
      {OSES.map((os) => (
        <label key={os} htmlFor={`os-${os}`}>
          <Mark name={os} size={13} />
          {OS_LABEL[os]}
        </label>
      ))}
    </fieldset>
  );
}

/* ---------------------------------------------------------------- log axis */

export type Axis = {
  lo: number;
  hi: number;
  ticks: { v: number; label: string }[];
  fmt: (v: number) => string;
  /** Values below this are noise; drawn as a shaded band. */
  floor?: { v: number; label: string };
};

export const pos = (a: Axis, v: number) => {
  const c = Math.min(Math.max(v, a.lo), a.hi);
  return ((Math.log10(c) - Math.log10(a.lo)) / (Math.log10(a.hi) - Math.log10(a.lo))) * 100;
};

export function timeAxis(values: number[]): Axis {
  const min = Math.min(...values);
  const max = Math.max(...values);
  const lo = [0.01, 0.1, 1].filter((t) => t <= min).at(-1) ?? 0.001;
  const hi = [60, 600, 3600, 36000].find((t) => t >= max * 1.15) ?? max * 1.5;
  const all = [
    { v: 0.001, label: "1 ms" },
    { v: 0.01, label: "10 ms" },
    { v: 0.1, label: "0.1 s" },
    { v: 1, label: "1 s" },
    { v: 10, label: "10 s" },
    { v: 60, label: "1 min" },
    { v: 600, label: "10 min" },
    { v: 3600, label: "1 h" },
  ];
  return { lo, hi, ticks: all.filter((t) => t.v >= lo && t.v <= hi), fmt: seconds };
}

export function diskAxis(values: number[]): Axis {
  const MB = 2 ** 20;
  const max = Math.max(...values);
  const hi = Math.max(max * 1.6, 2 ** 30);
  const all = [1, 10, 100, 1024, 10240, 102400].map((m) => ({
    v: m * MB,
    label: m >= 1024 ? `${m / 1024} GB` : `${m} MB`,
  }));
  return {
    lo: MB,
    hi,
    ticks: all.filter((t) => t.v <= hi),
    fmt: bytes,
    floor: { v: 20 * MB, label: "under 20 MB is noise" },
  };
}

function Grid({ axis }: { axis: Axis }) {
  return (
    <>
      {axis.floor && <span className="noise" style={{ width: `${pos(axis, axis.floor.v)}%` }} />}
      {axis.ticks.map((t) => (
        <span key={t.v} className="gridline" style={{ left: `${pos(axis, t.v)}%` }} />
      ))}
    </>
  );
}

function AxisLabels({ axis, top = false }: { axis: Axis; top?: boolean }) {
  return (
    <div className="relative h-5 font-mono text-[0.62rem] text-dim" aria-hidden="true">
      {axis.ticks.map((t, i) => (
        <span
          key={t.v}
          className={`absolute whitespace-nowrap ${top ? "top-0.5" : "top-1"}`}
          style={{
            left: `${pos(axis, t.v)}%`,
            transform: i === 0 ? "none" : `translateX(${pos(axis, t.v) > 92 ? "-100%" : "-50%"})`,
          }}
        >
          {t.label}
        </span>
      ))}
    </div>
  );
}

/* ---------------------------------------------------------------- dot plot */

export type Metric = "ready_s" | "disk_bytes";

function statLine(id: string, c: Cell, metric: Metric, axis: Axis): string {
  const name = toolById.get(id)?.label ?? id;
  if (c.kind !== "ok") return name;
  const s = c.r[metric];
  if (!s) return name;
  return `${name}: ${axis.fmt(s.median)} (middle half ${axis.fmt(s.p25)} to ${axis.fmt(s.p75)}, ${s.n} runs${c.partial ? " so far" : ""})`;
}

/** One row per repo, one mark per contender at its median, clove on top. */
export function DotPlot({
  runs,
  metric,
  axis,
  os,
  ids,
}: {
  runs: RepoRun[];
  metric: Metric;
  axis: Axis;
  os: Os;
  ids: string[];
}) {
  return (
    <div className="dotplot" data-os={os}>
      <div className="grid grid-cols-1 gap-x-4 pb-1 sm:grid-cols-[8.5rem_minmax(0,1fr)_12.5rem]">
        <span className="hidden sm:block" />
        <AxisLabels axis={axis} top />
      </div>
      {runs.map((run, i) => {
        const marks = ids
          .filter((id) => id !== "clove")
          .concat("clove")
          .map((id) => ({ id, c: run.cells[id] }))
          .filter(
            (m): m is { id: string; c: Extract<Cell, { kind: "ok" }> } =>
              m.c.kind === "ok" && !!m.c.r[metric],
          );
        const desc = marks.map((m) => statLine(m.id, m.c, metric, axis)).join("; ");
        const lanes = dodge(
          marks.map((m) => ({ id: m.id, x: pos(axis, m.c.r[metric]?.median ?? 0) })),
        );
        return (
          <div
            key={run.repo.id}
            data-reveal
            style={delay(i * 40)}
            className="grid grid-cols-[minmax(0,1fr)_auto] items-center gap-x-4 gap-y-1.5 border-t border-rule py-2.5 sm:grid-cols-[8.5rem_minmax(0,1fr)_12.5rem]"
          >
            <a
              href={`#repo-${run.repo.id}`}
              className="inline-flex min-w-0 items-center gap-2 font-mono text-[0.78rem] text-ink-2 no-underline hover:text-ink"
            >
              <span className="flex w-4 shrink-0 justify-center text-ink-2">
                <RepoMark id={run.repo.id} size={14} />
              </span>
              <span className="truncate">{run.repo.id}</span>
            </a>
            <div className="order-last col-span-2 sm:order-none sm:col-span-1">
              {marks.length ? (
                <div
                  className="track"
                  role="img"
                  // biome-ignore lint/a11y/noNoninteractiveTabindex: focus opens the row's tooltip
                  tabIndex={0}
                  data-tip-track
                  aria-label={`${run.repo.id}. ${desc}`}
                >
                  <Grid axis={axis} />
                  {marks.map(({ id, c }) => {
                    const s = STYLE[id];
                    const v = c.r[metric]?.median ?? 0;
                    return (
                      <span
                        key={id}
                        className={`dot ${id === "clove" ? "dot-clove" : ""} ${c.partial ? "opacity-60" : ""}`}
                        style={{
                          left: `${pos(axis, v)}%`,
                          top: `calc(50% + ${(lanes.get(id) ?? 0) * 8}px)`,
                        }}
                        data-id={id}
                      >
                        <Marker shape={s.shape} color={s.color} size={id === "clove" ? 15 : 12} />
                      </span>
                    );
                  })}
                  <RowTip run={run} metric={metric} axis={axis} ids={ids} />
                </div>
              ) : (
                <div className="track">
                  <Grid axis={axis} />
                  <span className="absolute inset-0 flex items-center pl-3 font-mono text-[0.68rem] text-dim">
                    {missingText(run)}
                  </span>
                </div>
              )}
            </div>
            <RowSummary run={run} metric={metric} axis={axis} />
          </div>
        );
      })}
      <div className="grid grid-cols-1 gap-x-4 sm:grid-cols-[8.5rem_minmax(0,1fr)_12.5rem]">
        <span className="hidden sm:block" />
        <AxisLabels axis={axis} />
      </div>
    </div>
  );
}

/** The row's tooltip, prerendered and hidden; tooltip.ts shows a copy of it.
 * Every tool of the row, fastest first, so overlapping marks all read. */
function RowTip({
  run,
  metric,
  axis,
  ids,
}: {
  run: RepoRun;
  metric: Metric;
  axis: Axis;
  ids: string[];
}) {
  const ok = ids
    .map((id) => ({ id, c: run.cells[id] }))
    .filter(
      (m): m is { id: string; c: Extract<Cell, { kind: "ok" }> } =>
        m.c.kind === "ok" && !!m.c.r[metric],
    )
    .sort((a, b) => (a.c.r[metric]?.median ?? 0) - (b.c.r[metric]?.median ?? 0));
  const rest = ids.filter((id) => !ok.some((m) => m.id === id));
  const label = (c: Cell) =>
    c.kind === "failed"
      ? `failed in all ${c.r.runs} runs`
      : c.kind === "unsupported"
        ? "can't run here"
        : "not run yet";
  return (
    <div className="tip-src" hidden>
      <p className="tip-head">
        {run.repo.id} · {metric === "ready_s" ? "time to ready" : "new disk"}
      </p>
      <ul className="tip-list">
        {ok.map(({ id, c }) => {
          const st = c.r[metric];
          if (!st) return null;
          const notes = [
            `middle half ${range(metric, axis, st.p25, st.p75)}`,
            c.partial
              ? `in progress, ${st.n} ${st.n === 1 ? "run" : "runs"} so far`
              : `${st.n} runs`,
          ];
          if (c.r.failed > 0) notes.push(`${c.r.failed} of ${c.r.runs} failed`);
          return (
            <li key={id} data-id={id} className="tip-row">
              <Marker shape={STYLE[id].shape} color={STYLE[id].color} size={10} />
              <span className="tip-name">{STYLE[id].short}</span>
              <span className="tip-bar" aria-hidden="true">
                <span
                  className="tip-med"
                  style={{ width: `${pos(axis, st.median)}%`, background: STYLE[id].color }}
                />
                <span
                  className="tip-whisk"
                  style={{
                    left: `${pos(axis, st.p25)}%`,
                    width: `${pos(axis, st.p75) - pos(axis, st.p25)}%`,
                  }}
                />
              </span>
              <span className="tip-val">{axis.fmt(st.median)}</span>
              <span className="tip-sub">{notes.join(" · ")}</span>
            </li>
          );
        })}
        {rest.map((id) => (
          <li key={id} data-id={id} className="tip-row tip-off">
            <Marker shape={STYLE[id].shape} color={STYLE[id].color} size={10} />
            <span className="tip-name">{STYLE[id].short}</span>
            <span className="tip-val">{label(run.cells[id])}</span>
          </li>
        ))}
      </ul>
      <p className="tip-foot">bars on the chart's log scale; whisker: middle half of runs</p>
    </div>
  );
}

/** "4.5 s to 4.9 s", with one more digit when the rounded ends are equal. */
function range(metric: Metric, axis: Axis, a: number, b: number): string {
  if (axis.fmt(a) !== axis.fmt(b)) return `${axis.fmt(a)} to ${axis.fmt(b)}`;
  const fine =
    metric === "disk_bytes"
      ? (v: number) => `${(v / 2 ** 20).toFixed(v < 2 ** 30 ? 1 : 0)} MB`
      : (v: number) => (v < 1 ? `${(v * 1000).toFixed(1)} ms` : `${v.toFixed(v < 60 ? 1 : 0)} s`);
  return fine(a) === fine(b) ? `all at ${axis.fmt(a)}` : `${fine(a)} to ${fine(b)}`;
}

function missingText(run: RepoRun): string {
  const states = Object.values(run.cells).map((c) => c.kind);
  if (states.includes("failed")) return "failed, see below";
  return "not run yet";
}

/** Marks closer than this (in % of the axis) move up or down a lane, so a
 * mark is never hidden under another. clove stays on the middle line. */
function dodge(marks: { id: string; x: number }[]): Map<string, number> {
  const gap = 2.2;
  const out = new Map<string, number>();
  const placed: { x: number; lane: number }[] = [];
  const order = [...marks].sort((a, b) =>
    a.id === "clove" ? -1 : b.id === "clove" ? 1 : a.x - b.x,
  );
  for (const m of order) {
    const lane =
      [0, -1, 1, -2, 2].find(
        (l) => !placed.some((p) => p.lane === l && Math.abs(p.x - m.x) < gap),
      ) ?? 0;
    placed.push({ x: m.x, lane });
    out.set(m.id, lane);
  }
  return out;
}

/** Right of a row: clove's number, and how it compares. */
function RowSummary({ run, metric, axis }: { run: RepoRun; metric: Metric; axis: Axis }) {
  const c = run.cells.clove;
  if (c.kind !== "ok" || !c.r[metric]) {
    return (
      <span className="text-right font-mono text-[0.7rem] text-dim sm:text-left">
        {Object.values(run.cells).some((x) => x.kind === "ok") ? "no clove run yet" : ""}
      </span>
    );
  }
  const v = c.r[metric]?.median ?? 0;
  const git = done(run.cells["git-worktree"], metric);
  const best = fastestOther(run, metric);
  let note: ReactNode = null;
  if (c.partial) note = <span className="text-dim">in progress</span>;
  else if (metric === "ready_s" && best && verdict(v, best.v) === "slower")
    note = <span className="text-peel">{STYLE[best.id].short} is faster</span>;
  else if (metric === "ready_s" && best && verdict(v, best.v) === "even")
    note = <span>tie with {STYLE[best.id].short}</span>;
  else if (git !== null && metric === "ready_s") note = <span>{times(git / v)} vs worktree</span>;
  else if (git !== null && metric === "disk_bytes") note = <span>worktree {axis.fmt(git)}</span>;
  return (
    <span className="flex items-baseline justify-end gap-2 font-mono text-[0.7rem] whitespace-nowrap text-muted sm:justify-start">
      <span className="text-[0.8rem] text-bottle">{axis.fmt(v)}</span>
      {note}
    </span>
  );
}

/* ---------------------------------------------------------------- repo marks */

/** A repo's brand mark, or its initial in a rounded square when it has none. */
export function RepoMark({ id, size = 16 }: { id: string; size?: number }) {
  if (hasMark(id)) return <Mark name={id} size={size} />;
  return (
    <svg width={size} height={size} viewBox="0 0 24 24" role="img" aria-label={id}>
      <title>{id}</title>
      <rect
        x="1.5"
        y="1.5"
        width="21"
        height="21"
        rx="6"
        fill="none"
        stroke="currentColor"
        strokeWidth="2"
      />
      <text
        x="12"
        y="16.6"
        textAnchor="middle"
        fontSize="13"
        fontFamily="var(--font-mono)"
        fill="currentColor"
      >
        {id[0].toUpperCase()}
      </text>
    </svg>
  );
}

/** Toolchains without a mark of their own borrow one. */
const ALIAS: Record<string, string> = { mix: "elixir", make: "" };

export function ToolchainMark({ name, size = 11 }: { name: string; size?: number }) {
  const key = ALIAS[name] ?? name;
  if (key && hasMark(key)) return <Mark name={key} size={size} />;
  // A plain package box.
  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth="2"
      strokeLinejoin="round"
      aria-hidden="true"
    >
      <path d="M12 2.5 21 7v10l-9 4.5L3 17V7Z M3 7l9 4.5L21 7M12 11.5v10" />
    </svg>
  );
}

const hasMark = (k: string) => k === "cal.com" || k in MARKS;
