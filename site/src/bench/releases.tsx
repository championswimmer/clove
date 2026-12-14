// The per-release charts: every release's own CLI, timed on synthetic repos
// (site/scripts/bench-release.mjs), from bench-history.json. One panel per
// command (new, init, rm), the one that moved most first. HTML marks over a
// stretched SVG for the lines and bands, like the other charts on the page;
// the tooltips are bench/tooltip.ts's. One block per OS, shown by the page's
// macOS/Linux switch (`data-os`).
import type { CSSProperties } from "react";
import history from "../data/bench-history.json";
import { Marker } from "./charts";
import { OS_LABEL, OSES, type Os, type Shape, seconds } from "./data";

type Stat = { median: number; p25: number; p75: number; n: number };
type Mode = {
  new: Stat;
  rm: Stat;
  job_medians: number[];
  steps: Record<string, number>;
  missed_spare?: number;
  failed_steps?: string[];
};
type Release = {
  version: string;
  date: string | null;
  run: string | null;
  jobs: number;
  failed_jobs?: number;
  init: Stat;
  cold: Mode;
  spare: Mode | null;
  moved?: Mode | null;
};
type Workload = {
  method: {
    files: number;
    ignored: number;
    uv_packages?: number;
    warmup: number;
    cycles: number;
    runner: string;
    machine: string;
    /** Set when it ran in a VM: its kind (Lima) and the host's machine. */
    vm?: string;
    host?: string | null;
    git: string;
  };
  releases: Release[];
  skipped: { version: string; reason: string }[];
};

type Platform = { workloads: Record<string, Workload> };
const platforms =
  (history as unknown as { platforms: Partial<Record<Os, Platform>> }).platforms ?? {};

const d = (ms: number) => ({ "--d": `${ms}ms` }) as CSSProperties;
const fmt = (ms: number) => seconds(ms / 1000);
const pct = (ratio: number) => `${ratio < 1 ? "−" : "+"}${Math.round(Math.abs(1 - ratio) * 100)}%`;

/** Short labels for the `clove new` changes the data shows, from their PR titles. */
const NOTES: Record<string, string> = {
  "0.1.23": "checkout fast path, real git",
  "0.1.25": "spare clone",
  "0.1.27": "venvs moved, not re-synced",
};

type Series = {
  id: string;
  label: string;
  color: string;
  shape: Shape;
  get: (r: Release) => Stat | null | undefined;
  /** Its first point is compared with this series' point one release earlier. */
  from?: string;
};
type Metric = { id: string; title: string; unit: string; series: Series[] };

function metrics(w: Workload): Metric[] {
  const hasMoved = w.releases.some((r) => r.moved);
  const cold = { color: "var(--peel)", shape: "circle" as const };
  const spare = { color: "var(--bottle)", shape: "ring" as const };
  return [
    {
      id: "new",
      title: "clove new",
      unit: "cycles",
      series: [
        { id: "cold", label: "cold", ...cold, get: (r) => r.cold?.new },
        { id: "spare", label: "with a spare", ...spare, get: (r) => r.spare?.new, from: "cold" },
        ...(hasMoved
          ? [
              {
                id: "moved",
                label: "base moved",
                color: "#9085e9",
                shape: "diamond" as const,
                get: (r: Release) => r.moved?.new,
              },
            ]
          : []),
      ],
    },
    {
      id: "init",
      title: "clove init",
      unit: "jobs",
      series: [
        { id: "init", label: "init", color: "var(--ink-2)", shape: "square", get: (r) => r.init },
      ],
    },
    {
      id: "rm",
      title: "clove rm",
      unit: "cycles",
      series: [
        { id: "cold", label: "cold clone", ...cold, get: (r) => r.cold?.rm },
        { id: "spare", label: "spare clone", ...spare, get: (r) => r.spare?.rm },
      ],
    },
  ];
}

/** How far the main series moved: its slowest median over its fastest. */
function moved(m: Metric, rs: Release[]): number {
  const v = rs.flatMap((r) => {
    const s = m.series[0].get(r);
    return s ? [s.median] : [];
  });
  return v.length ? Math.max(...v) / Math.min(...v) : 1;
}

/* ---------------------------------------------------------------- axes */

// Tick candidates in ms, round in the unit they print in.
const TICKS_COARSE = [
  10, 20, 50, 100, 200, 500, 1000, 2000, 5000, 10000, 20000, 60000, 120000, 300000, 600000, 1200000,
];
const TICKS_FINE = [
  10, 15, 20, 30, 50, 70, 100, 150, 200, 300, 500, 700, 1000, 1500, 2000, 3000, 5000, 7000, 10000,
  15000, 20000, 30000, 60000, 90000, 120000, 180000, 300000, 600000,
];

/** Log axis from lo to lo * span. Every panel gets the same span, so a
 * halving is the same height in each and the steepest panel is the one that
 * moved most. */
function axis(rs: Release[], m: Metric, span: number) {
  const vals = rs.flatMap((r) =>
    m.series.flatMap((s) => {
      const st = s.get(r);
      return st ? [st.p25, st.p75] : [];
    }),
  );
  const min = Math.min(...vals);
  const max = Math.max(...vals);
  // Centre the data in the shared span.
  const lo = Math.sqrt((min * max) / span);
  const hi = lo * span;
  const y = (ms: number) => {
    const c = Math.min(Math.max(ms, lo), hi);
    return 100 - ((Math.log10(c) - Math.log10(lo)) / Math.log10(span)) * 100;
  };
  const ticks = (span < 5 ? TICKS_FINE : TICKS_COARSE).filter((t) => t >= lo && t <= hi);
  return { y, ticks, lo, hi };
}

function needed(rs: Release[], m: Metric): number {
  const vals = rs.flatMap((r) =>
    m.series.flatMap((s) => {
      const st = s.get(r);
      return st ? [st.p25, st.p75] : [];
    }),
  );
  return vals.length ? (Math.max(...vals) * 1.25) / (Math.min(...vals) * 0.8) : 2;
}

/* ------------------------------------------------------------- changes */

type Change = { i: number; series: Series; ratio: number };

function byRelease(cs: Change[]): Map<number, Change[]> {
  const m = new Map<number, Change[]>();
  for (const c of cs) m.set(c.i, [...(m.get(c.i) ?? []), c]);
  return m;
}

/** Releases where a series clearly changed from the release before: by more
 * than a quarter, and the middle halves of their cycles don't overlap. The
 * four releases with the biggest change. Not for init: one run per job is
 * too few to call. */
function changes(rs: Release[], m: Metric): Change[] {
  if (m.unit === "jobs") return [];
  const out: Change[] = [];
  for (let i = 1; i < rs.length; i++) {
    for (const s of m.series) {
      const b = s.get(rs[i]);
      let a = s.get(rs[i - 1]);
      if (!a && s.from) a = m.series.find((x) => x.id === s.from)?.get(rs[i - 1]);
      if (!a || !b) continue;
      const ratio = b.median / a.median;
      const clear = ratio < 1 ? b.p75 < a.p25 : b.p25 > a.p75;
      if (clear && Math.abs(Math.log(ratio)) > Math.log(1.25)) out.push({ i, series: s, ratio });
    }
  }
  const size = (c: Change) => Math.abs(Math.log(c.ratio));
  const top = [...byRelease(out)]
    .map(([i, cs]) => ({ i, max: Math.max(...cs.map(size)) }))
    .sort((a, b) => b.max - a.max)
    .slice(0, 4)
    .map((g) => g.i);
  return out.filter((c) => top.includes(c.i)).sort((a, b) => size(b) - size(a));
}

/* ---------------------------------------------------------------- panel */

function path(rs: Release[], s: Series, y: (ms: number) => number, x: (i: number) => number) {
  const pts = rs.flatMap((r, i) => {
    const st = s.get(r);
    return st ? [`${x(i)},${y(st.median)}`] : [];
  });
  return pts.length > 1 ? `M${pts.join("L")}` : null;
}

function band(rs: Release[], s: Series, y: (ms: number) => number, x: (i: number) => number) {
  const idx = rs.flatMap((r, i) => (s.get(r) ? [i] : []));
  if (idx.length < 2) return null;
  const st = (i: number) => s.get(rs[i]) as Stat;
  const top = idx.map((i) => `${x(i)},${y(st(i).p75)}`);
  const bot = [...idx].reverse().map((i) => `${x(i)},${y(st(i).p25)}`);
  return `M${top.join("L")}L${bot.join("L")}Z`;
}

function Panel({
  rs,
  m,
  span,
  labels,
  id,
}: {
  rs: Release[];
  m: Metric;
  span: number;
  labels: boolean;
  id: string;
}) {
  const n = rs.length;
  const x = (i: number) => (n === 1 ? 50 : (i / (n - 1)) * 100);
  const { y, ticks, lo, hi } = axis(rs, m, span);
  // One numbered mark per release with a clear change, explained below the panel.
  const groups = [...byRelease(changes(rs, m))].sort((a, b) => a[0] - b[0]);
  const barX = (ms: number) =>
    ((Math.log10(Math.min(Math.max(ms, lo), hi)) - Math.log10(lo)) / Math.log10(span)) * 100;
  const main = m.series[0];
  const first = rs.find((r) => main.get(r));
  const last = [...rs].reverse().find((r) => main.get(r));
  // Version labels: every k-th, more of them on wider screens; the last always.
  const every = (k: number, i: number) =>
    i === n - 1 || (i % k === 0 && n - 1 - i >= Math.ceil(k * 0.6));
  const kWide = Math.max(1, Math.ceil(n / 17));
  const kNarrow = Math.max(1, Math.ceil(n / 4.5));

  return (
    <div className="border-t border-rule pt-3 first:border-t-0 first:pt-0">
      <div className="flex flex-wrap items-baseline justify-between gap-x-4 gap-y-1">
        <span className="font-mono text-[0.78rem] text-ink">{m.title}</span>
        {first && last && first !== last && (
          <span className="font-mono text-[0.7rem] text-muted">
            {main.label}: v{first.version} {fmt(main.get(first)?.median ?? 0)}, v{last.version}{" "}
            {fmt(main.get(last)?.median ?? 0)}
          </span>
        )}
      </div>
      <div className={`relative ${labels ? "h-[200px] sm:h-[230px]" : "h-[170px] sm:h-[200px]"}`}>
        <div
          className={`absolute top-6 right-2 left-12 sm:right-4 sm:left-14 ${labels ? "bottom-8" : "bottom-2"}`}
        >
          {ticks.map((t) => (
            <div key={t} className="absolute inset-x-0" style={{ top: `${y(t)}%` }}>
              <span className="absolute inset-x-0 h-px bg-rule" />
              <span className="absolute right-full mr-2 -translate-y-1/2 whitespace-nowrap font-mono text-[0.6rem] text-dim">
                {fmt(t)}
              </span>
            </div>
          ))}
          <svg
            viewBox="0 0 100 100"
            preserveAspectRatio="none"
            className="absolute inset-0 h-full w-full overflow-visible"
            aria-hidden="true"
          >
            {groups.map(([i]) => (
              <line
                key={i}
                x1={x(i)}
                x2={x(i)}
                y1={0}
                y2={100}
                stroke="var(--ink-2)"
                strokeOpacity={0.3}
                strokeDasharray="2 4"
                vectorEffect="non-scaling-stroke"
              />
            ))}
            {m.series.map((s) => {
              const b = band(rs, s, y, x);
              const l = path(rs, s, y, x);
              return (
                <g key={s.id}>
                  {b && <path d={b} fill={s.color} fillOpacity={0.15} />}
                  {l && (
                    <path
                      d={l}
                      fill="none"
                      stroke={s.color}
                      strokeWidth={1.8}
                      strokeLinejoin="round"
                      vectorEffect="non-scaling-stroke"
                    />
                  )}
                </g>
              );
            })}
          </svg>

          {groups.map(([i], k) => {
            const px = x(i);
            return (
              <span
                key={i}
                className="pointer-events-none absolute -top-[1.35rem] z-[3] flex h-4 min-w-4 -translate-x-1/2 items-center justify-center rounded-full border border-ink-2/40 bg-paper font-mono text-[0.55rem] text-ink-2"
                style={{ left: `${px}%` }}
                aria-hidden="true"
              >
                {k + 1}
              </span>
            );
          })}

          {rs.map((r, i) => {
            const w = 100 / Math.max(n, 1);
            const desc = m.series
              .flatMap((s) => {
                const st = s.get(r);
                return st ? [`${s.label} ${fmt(st.median)}`] : [];
              })
              .join(", ");
            return (
              <div
                key={r.version}
                className="absolute inset-y-0 cursor-crosshair rounded-md outline-none focus-visible:outline focus-visible:outline-1 focus-visible:outline-bottle/60"
                style={{ left: `${x(i) - w / 2}%`, width: `${w}%` }}
                role="img"
                // biome-ignore lint/a11y/noNoninteractiveTabindex: focus opens the release's tooltip
                tabIndex={0}
                data-tip-track
                aria-label={`${m.title}, v${r.version}: ${desc}`}
              >
                {m.series.map((s) => {
                  const st = s.get(r);
                  if (!st) return null;
                  return (
                    <span
                      key={s.id}
                      className="dot absolute left-1/2 flex -translate-x-1/2 -translate-y-1/2 p-[3px] [&.on]:z-[2] [&.on>svg]:scale-[1.45] [&>svg]:transition-transform"
                      style={{ top: `${y(st.median)}%` }}
                      data-id={`${id}-${s.id}`}
                    >
                      <Marker shape={s.shape} color={s.color} size={9} />
                    </span>
                  );
                })}
                <Tip rs={rs} i={i} m={m} barX={barX} id={id} />
              </div>
            );
          })}
        </div>

        {labels && (
          <div className="absolute right-2 bottom-0 left-12 h-6 sm:right-4 sm:left-14">
            {rs.map((r, i) => {
              const wide = every(kWide, i);
              const narrow = every(kNarrow, i);
              if (!wide && !narrow) return null;
              const px = x(i);
              return (
                <span
                  key={r.version}
                  className={`absolute top-1 whitespace-nowrap font-mono text-[0.6rem] text-muted ${narrow ? "" : "hidden sm:block"} ${wide ? "" : "sm:hidden"}`}
                  style={{
                    left: `${px}%`,
                    transform: `translateX(${px > 97 ? "-100%" : px < 3 ? "0" : "-50%"})`,
                  }}
                >
                  {r.version}
                </span>
              );
            })}
          </div>
        )}
      </div>
      {groups.length ? (
        <ol className="m-0 mt-1 flex list-none flex-wrap gap-x-5 gap-y-1 p-0 font-mono text-[0.66rem] text-muted">
          {groups.map(([i, cs], k) => (
            <li key={i}>
              <span className="text-ink-2">
                {k + 1}. v{rs[i].version}
              </span>{" "}
              {cs.map((c) => `${c.series.label} ${pct(c.ratio)}`).join(", ")}
              {m.id === "new" && NOTES[rs[i].version] ? `: ${NOTES[rs[i].version]}` : ""}
            </li>
          ))}
        </ol>
      ) : null}
    </div>
  );
}

/** A release's tooltip for one panel, prerendered and hidden; tooltip.ts
 * shows a copy. */
function Tip({
  rs,
  i,
  m,
  barX,
  id,
}: {
  rs: Release[];
  i: number;
  m: Metric;
  barX: (ms: number) => number;
  id: string;
}) {
  const r = rs[i];
  const prev = i > 0 ? rs[i - 1] : null;
  const firstWith = (s: Series) => rs.find((x) => s.get(x));
  return (
    <div className="tip-src" hidden>
      <p className="tip-head">
        v{r.version}
        {r.date ? ` · ${r.date}` : ""} · {m.title}
      </p>
      <ul className="tip-list">
        {m.series.map((s) => {
          const st = s.get(r);
          if (!st) {
            const f = firstWith(s);
            return (
              <li key={s.id} data-id={`${id}-${s.id}`} className="tip-row tip-off">
                <Marker shape={s.shape} color={s.color} size={10} />
                <span className="tip-name">{s.label}</span>
                <span className="tip-val">{f ? `from v${f.version}` : "none"}</span>
              </li>
            );
          }
          const before = prev ? s.get(prev) : null;
          const notes = [
            `middle half ${range(st.p25, st.p75)}`,
            m.unit === "jobs" ? `${st.n} runs, one per job` : `${r.jobs} jobs, ${st.n} ${m.unit}`,
          ];
          if (before) notes.push(`${pct(st.median / before.median)} vs v${prev?.version}`);
          return (
            <li key={s.id} data-id={`${id}-${s.id}`} className="tip-row">
              <Marker shape={s.shape} color={s.color} size={10} />
              <span className="tip-name">{s.label}</span>
              <span className="tip-bar" aria-hidden="true">
                <span
                  className="tip-med"
                  style={{ width: `${barX(st.median)}%`, background: s.color }}
                />
                <span
                  className="tip-whisk"
                  style={{ left: `${barX(st.p25)}%`, width: `${barX(st.p75) - barX(st.p25)}%` }}
                />
              </span>
              <span className="tip-val">{fmt(st.median)}</span>
              <span className="tip-sub">{notes.join(" · ")}</span>
            </li>
          );
        })}
      </ul>
      <p className="tip-foot">
        bars on the panel's log scale; whisker: middle half of{" "}
        {m.unit === "jobs" ? "runs" : "cycles"}
      </p>
    </div>
  );
}

function range(a: number, b: number): string {
  if (fmt(a) !== fmt(b)) return `${fmt(a)} to ${fmt(b)}`;
  return `${a.toFixed(0)} to ${b.toFixed(0)} ms`;
}

function Legend({ ms }: { ms: Metric[] }) {
  const seen = new Map<string, Series>();
  for (const m of ms) for (const s of m.series) if (!seen.has(s.label)) seen.set(s.label, s);
  const shown = [...seen.values()].filter((s) => !["cold clone", "spare clone"].includes(s.label));
  return (
    <div className="flex flex-wrap gap-x-4 gap-y-1.5 font-mono text-[0.68rem] text-muted">
      {shown.map((s) => (
        <span key={s.label} className="inline-flex items-center gap-1.5">
          <Marker shape={s.shape} color={s.color} size={10} />
          {s.label}
        </span>
      ))}
      <span className="inline-flex items-center gap-1.5">
        <span className="h-2.5 w-4 rounded-sm bg-ink-2/15" />
        middle half
      </span>
    </div>
  );
}

/** The charts for one workload: a panel per command, the one that moved most first. */
function WorkloadChart({
  os,
  w,
  id,
  title,
  bare = false,
}: {
  os: Os;
  w: Workload;
  id: string;
  title: string;
  bare?: boolean;
}) {
  const rs = w.releases;
  const ms = metrics(w)
    .filter((m) => rs.some((r) => m.series[0].get(r)))
    .sort((a, b) => moved(b, rs) - moved(a, rs));
  const span = Math.max(...ms.map((m) => needed(rs, m)));
  const jobs = Math.max(...rs.map((r) => r.jobs));
  const meth = w.method;
  return (
    <figure
      data-reveal={bare ? undefined : true}
      className={bare ? "m-0" : "glass m-0 px-4 py-5 sm:px-6"}
    >
      <div className="mb-4 flex flex-wrap items-baseline justify-between gap-3">
        <span className="font-mono text-[0.8rem] text-ink">{title}</span>
        <Legend ms={ms} />
      </div>
      <div className="grid gap-4">
        {ms.map((m, i) => (
          <Panel
            key={m.id}
            rs={rs}
            m={m}
            span={span}
            labels={i === ms.length - 1}
            id={`${id}-${m.id}`}
          />
        ))}
      </div>
      <figcaption className="mt-4 text-[0.82rem] leading-[1.5] text-muted">
        {summary(rs)} {runnerText(meth)}; git is {gitText(os, meth.git)}. Each release's CLI made
        and removed a clone {meth.cycles} times after {meth.warmup} warm-up
        {gitHub(meth.runner)
          ? `, on ${jobs} runners per release`
          : jobs > 1
            ? `, in ${jobs} runs`
            : ""}
        . Log scales, the same ratio per height in every panel.
        {w.skipped.length
          ? ` No result: ${w.skipped.map((s) => `v${s.version} (${s.reason})`).join(", ")}.`
          : null}
      </figcaption>
    </figure>
  );
}

/** GitHub's hosted runners are named after their image (macos-26). */
const gitHub = (runner: string) => runner.startsWith("macos-");

function runnerText(m: Workload["method"]): string {
  if (gitHub(m.runner)) return `GitHub ${m.runner} runner (${m.machine})`;
  if (m.vm) return `A ${m.vm} VM (${m.machine}) on a dedicated Mac (${m.host ?? "unknown"})`;
  return `A dedicated Mac (${m.machine})`;
}

function gitText(os: Os, g: string): string {
  const version = g.match(/git version (\S+)/)?.[1];
  if (os === "linux") return `the distro's git${version ? ` (${version})` : ""}`;
  if (g.startsWith("/usr/bin/git"))
    return "/usr/bin/git, the default macOS git (the Xcode launcher)";
  return g.split(",")[0];
}

/** One plain sentence on cold `clove new`, from the data. */
function summary(rs: Release[]): string {
  const a = rs[0]?.cold?.new;
  const b = rs.at(-1)?.cold?.new;
  if (!a || !b) return "";
  const r = b.median / a.median;
  const spare = rs.at(-1)?.spare?.new;
  const tail = spare ? ` With a spare, v${rs.at(-1)?.version} takes ${fmt(spare.median)}.` : "";
  if (r > 0.8 && r < 1.25)
    return `Cold clove new barely changed: ${fmt(a.median)} in v${rs[0].version}, ${fmt(b.median)} in v${rs.at(-1)?.version}.${tail}`;
  return `Cold clove new went from ${fmt(a.median)} in v${rs[0].version} to ${fmt(b.median)} in v${rs.at(-1)?.version}.${tail}`;
}

export function Releases() {
  return (
    <>
      {OSES.map((os) => (
        <div key={os} data-os={os}>
          <OsReleases os={os} />
        </div>
      ))}
    </>
  );
}

function OsReleases({ os }: { os: Os }) {
  const workloads = platforms[os]?.workloads ?? {};
  const main = workloads.mono ?? workloads.small;
  if (!main?.releases.length) {
    return (
      <p className="glass px-5 py-4 text-ink-2">
        Releases are not benchmarked on {OS_LABEL[os]} yet.
      </p>
    );
  }
  const small = workloads.mono ? workloads.small : undefined;
  const m = main.method;
  return (
    <div className="grid gap-6">
      <WorkloadChart
        os={os}
        w={main}
        id={`rel-${os}-main`}
        title={
          workloads.mono
            ? `${m.files.toLocaleString("en-US")} tracked files, ${m.ignored.toLocaleString("en-US")} ignored, ${m.uv_packages ?? 0} uv packages`
            : `${m.files.toLocaleString("en-US")} tracked files, ${m.ignored.toLocaleString("en-US")} ignored`
        }
      />
      {small?.releases.length ? (
        <details data-reveal style={d(120)} className="setup glass px-4 py-4 sm:px-6">
          <summary className="cursor-pointer font-mono text-[0.78rem] text-ink-2">
            the small repo ({small.method.files.toLocaleString("en-US")} tracked files,{" "}
            {small.method.ignored.toLocaleString("en-US")} ignored, no uv)
          </summary>
          <div className="mt-4">
            <WorkloadChart
              os={os}
              w={small}
              id={`rel-${os}-small`}
              bare
              title={`${small.method.files.toLocaleString("en-US")} tracked files, ${small.method.ignored.toLocaleString("en-US")} ignored`}
            />
          </div>
        </details>
      ) : null}
    </div>
  );
}
