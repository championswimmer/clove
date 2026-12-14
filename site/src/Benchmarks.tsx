// /benchmarks/: the suite (scripts/bench, bench-suite.json), then bench_new per
// release (bench-history.json). See docs/benchmarks.md.
//
// The macOS/Linux switch is two radios at the top of <main>; CSS shows the
// blocks for the checked one (`data-os`). No JavaScript, so it prerenders.
import type { ReactNode } from "react";
import { DotPlot, delay, diskAxis, Legend, Marker, OsSwitch, timeAxis } from "./bench/charts";
import {
  byOs,
  bytes,
  CROSS_CHECK,
  cloveVersion,
  defaultOs,
  done,
  hostOf,
  machineById,
  machineLine,
  OS_LABEL,
  OSES,
  type Os,
  runOn,
  STYLE,
  type Summary,
  seconds,
  suite,
  summarize,
  times,
  tools,
  versionOf,
} from "./bench/data";
import { Releases } from "./bench/releases";
import { RepoCards } from "./bench/repos";
import { Mark } from "./brand-icons";
import { REPO } from "./components";
import { Backdrop, FooterLinks, Nav } from "./layout";
import { Kicker } from "./visuals";

const code = (s: string) => <code className="font-mono text-[0.88em] text-ink">{s}</code>;

const TIME_IDS = ["git-worktree", "worktrunk", "gtr", "wtp", "rift", "clove-spare", "clove"];
const DISK_IDS = ["git-worktree", "worktrunk", "gtr", "wtp", "rift", "clove"];
const idsFor = (os: Os, ids: string[]) =>
  ids.filter((id) => byOs[os].some((r) => r.cells[id].kind !== "unsupported"));

function values(metric: "ready_s" | "disk_bytes", ids: string[]) {
  const out: number[] = [];
  for (const os of OSES)
    for (const run of byOs[os])
      for (const id of ids) {
        const c = run.cells[id];
        const v = c.kind === "ok" ? c.r[metric]?.median : undefined;
        if (v !== undefined) out.push(v);
      }
  return out;
}

/* ---------------------------------------------------------------- hero */

function Stat({
  big,
  label,
  sub,
  i,
}: {
  big: ReactNode;
  label: ReactNode;
  sub: ReactNode;
  i: number;
}) {
  return (
    <div data-reveal style={delay(i * 70)} className="glass min-w-0 px-5 py-5">
      <div className="text-[2.6rem] leading-none tracking-[-0.03em] text-bottle sm:text-[3.1rem]">
        {big}
      </div>
      <div className="mt-3 text-[0.98rem] leading-[1.35] text-ink">{label}</div>
      <div className="mt-2 font-mono text-[0.66rem] leading-[1.6] text-muted">{sub}</div>
    </div>
  );
}

function exceptions(s: Summary): string {
  const out: string[] = [];
  if (s.even.length) out.push(`about even on ${s.even.join(", ")} (within 5%)`);
  if (s.slower.length) out.push(`slower on ${s.slower.join(", ")}`);
  return out.length ? `${out.join("; ")}.` : "every repo run so far.";
}

function HeroStats({ os, s }: { os: Os; s: Summary }) {
  const machines = [...new Set(byOs[os].map((r) => r.machine?.id).filter((m): m is string => !!m))]
    .map((m) => machineById.get(m))
    .filter((m) => !!m);
  const host = hostOf(machines);
  return (
    <div data-os={os}>
      {s.repos ? (
        <div className="grid gap-3 sm:grid-cols-2 lg:grid-cols-4">
          <Stat
            i={0}
            big={s.vsWorktree ? times(s.vsWorktree) : "-"}
            label={<>faster than {code("git worktree add")} plus setup</>}
            sub={`median over ${s.repos} repos${s.vsWorktreeSpare ? `; ${times(s.vsWorktreeSpare)} with a spare clone ready` : ""}`}
          />
          <Stat
            i={1}
            big={s.vsBest ? times(s.vsBest) : "-"}
            label="faster than the fastest other tool"
            sub={`whichever tool was fastest on each repo, median over ${s.compared} repos`}
          />
          <Stat
            i={2}
            big={s.diskClove !== null ? bytes(s.diskClove) : "-"}
            label="new disk per worktree"
            sub={`median over ${s.diskRepos} repos, against ${s.diskWorktree !== null ? bytes(s.diskWorktree) : "-"} for git worktree plus setup. Under 20 MB on ${s.diskSmall} of ${s.diskRepos}.`}
          />
          <Stat
            i={3}
            big={
              <>
                {s.cloveFastest}
                <span className="text-[0.55em] text-muted"> of {s.compared}</span>
              </>
            }
            label="repos where clove is the fastest"
            sub={exceptions(s)}
          />
        </div>
      ) : (
        <p className="glass px-5 py-4 text-ink-2">No {OS_LABEL[os]} results yet.</p>
      )}
      <p className="mt-4 mb-0 font-mono text-[0.68rem] leading-[1.7] text-dim">
        {machines.map((m) => machineLine(m)).join("; ")}
        {host ? `, on one ${host}` : ""}. clove {cloveVersion()}, spare off unless it says so.
        {s.repos < s.total
          ? ` ${s.repos} of ${s.total} repos finished on ${OS_LABEL[os]} so far; the rest are coming.`
          : ""}
      </p>
    </div>
  );
}

/** Repos an OS has no finished clove and git worktree results for yet. */
function Pending() {
  const lines = OSES.map((os) => {
    const ids = byOs[os]
      .filter((r) => done(r.cells.clove) === null || done(r.cells["git-worktree"]) === null)
      .map((r) => r.repo.id);
    if (!ids.length) return null;
    const list = ids.length > 1 ? `${ids.slice(0, -1).join(", ")} and ${ids.at(-1)}` : ids[0];
    return `${OS_LABEL[os]} results for ${list} are still to come. We'll add them when the suite finishes.`;
  }).filter((l): l is string => !!l);
  if (!lines.length) return null;
  return (
    <p className="mt-4 mb-0 max-w-[44rem] border-l-2 border-peel/50 pl-3 text-[0.95rem] leading-[1.5] text-ink-2">
      {lines.join(" ")}
    </p>
  );
}

/* ---------------------------------------------------------------- sections */

function Section({
  id,
  kicker,
  title,
  copy,
  aside,
  children,
}: {
  id: string;
  kicker: string;
  title: string;
  copy: ReactNode;
  aside?: ReactNode;
  children: ReactNode;
}) {
  return (
    <section id={id} className="mx-auto max-w-[76rem] px-5 py-12 sm:px-8 sm:py-16">
      <div data-reveal>
        <Kicker>{kicker}</Kicker>
      </div>
      <div className="mt-4 flex flex-wrap items-end justify-between gap-x-8 gap-y-5">
        <div className="min-w-0 max-w-[44rem]">
          <h2 className="m-0 text-[1.9rem] leading-[1.1] font-normal tracking-[-0.02em] sm:text-[2.5rem]">
            {title}
          </h2>
          <div className="mt-4 text-[1.02rem] leading-[1.6] text-ink-2">{copy}</div>
        </div>
        {aside}
      </div>
      <div className="mt-8">{children}</div>
    </section>
  );
}

function PlotCard({
  metric,
  title,
  ids,
}: {
  metric: "ready_s" | "disk_bytes";
  title: string;
  ids: string[];
}) {
  const v = values(metric, ids);
  const axis = metric === "ready_s" ? timeAxis(v) : diskAxis(v);
  return (
    <figure data-reveal className="glass m-0 min-w-0 px-4 py-5 sm:px-6">
      <div className="mb-3 flex flex-wrap items-center justify-between gap-x-6 gap-y-3">
        <figcaption className="font-mono text-[0.78rem] text-ink">{title}</figcaption>
        {OSES.map((os) => (
          <div key={os} data-os={os}>
            <Legend ids={idsFor(os, ids)} />
          </div>
        ))}
      </div>
      {OSES.map((os) => (
        <DotPlot
          key={os}
          os={os}
          runs={byOs[os]}
          metric={metric}
          axis={axis}
          ids={idsFor(os, ids)}
        />
      ))}
    </figure>
  );
}

/* ---------------------------------------------------------------- contenders */

const ABOUT: Record<string, ReactNode> = {
  "git-worktree": (
    <>
      {code("git worktree add -b")}, copy the env files, run the setup script. What you'd do by
      hand. The baseline.
    </>
  ),
  clove: (
    <>
      {code("clove new")} clones a golden image that {code("clove init")} built once, with
      dependencies and build outputs in it. Setup steps whose inputs didn't change are skipped.
    </>
  ),
  "clove-spare": (
    <>
      The same, with a clone already mounted before the run, untimed. macOS only: on Linux a clone
      is a btrfs snapshot, with nothing to mount.
    </>
  ),
  worktrunk: (
    <>
      {code("wt switch --create")} with two blocking hooks: one reflinks every ignored file from the
      main checkout, the other runs the setup script.
    </>
  ),
  gtr: (
    <>
      {code("git gtr new")}, set to copy the env files and the dependency folders from the main
      checkout, then run the setup script as its post-create hook.
    </>
  ),
  wtp: (
    <>
      {code("wtp add -b")} with post-create hooks that copy the env files and run the setup script.
      It copies byte by byte, so dependency folders aren't copied.
    </>
  ),
  rift: (
    <>
      {code("rift create --copy-all")} makes a copy-on-write copy of the whole warm checkout. Then{" "}
      {code("git switch -c")} and the setup script. It needs reflinks: btrfs or XFS on Linux.
    </>
  ),
};

function Contenders() {
  return (
    <ul className="m-0 grid list-none gap-3 p-0 md:grid-cols-2">
      {tools.map((t, i) => {
        const s = STYLE[t.id];
        const v = versionOf(t);
        return (
          <li
            key={t.id}
            data-reveal
            style={delay((i % 2) * 70)}
            className={`glass min-w-0 px-5 py-4 ${t.id === "clove" ? "glow-green" : ""}`}
          >
            <div className="flex flex-wrap items-baseline justify-between gap-x-3 gap-y-1">
              <a
                href={t.url}
                className="inline-flex items-center gap-2 font-mono text-[0.9rem] text-ink no-underline hover:text-bottle"
              >
                <MarkerFor id={t.id} />
                {t.label}
              </a>
              {v && <span className="font-mono text-[0.66rem] text-dim">{v}</span>}
            </div>
            <p className="mt-2 mb-0 text-[0.92rem] leading-[1.5] text-ink-2">{ABOUT[t.id]}</p>
            <span className="sr-only">{s.short}</span>
          </li>
        );
      })}
    </ul>
  );
}

function MarkerFor({ id }: { id: string }) {
  const s = STYLE[id];
  return <Marker shape={s.shape} color={s.color} size={12} />;
}

/* ---------------------------------------------------------------- cross-check */

function CrossCheck() {
  if (!CROSS_CHECK.length) return null;
  return (
    <div className="grid gap-4 lg:grid-cols-2">
      {CROSS_CHECK.map((mid, k) => {
        const m = machineById.get(mid);
        if (!m) return null;
        const os = m.os as Os;
        const rows = suite.repos
          .map((repo) => ({
            ci: runOn(repo, mid),
            vm: byOs[os]?.find((r) => r.repo.id === repo.id),
          }))
          .filter(
            ({ ci }) => ci.cells.clove.kind === "ok" && ci.cells["git-worktree"].kind === "ok",
          );
        return (
          <div key={mid} data-reveal style={delay(k * 80)} className="glass min-w-0 px-5 py-5">
            <p className="m-0 flex items-center gap-2 font-mono text-[0.8rem] text-ink">
              <Mark name={os} size={14} />
              {m.runner}
            </p>
            <p className="mt-1 mb-0 font-mono text-[0.64rem] leading-[1.6] text-dim">
              {m.cpu}, {m.cpus} CPUs, {m.mem_gb} GB, {m.fs}
            </p>
            <table className="mt-4 w-full border-collapse font-mono text-[0.72rem]">
              <thead>
                <tr className="text-left text-[0.62rem] text-dim">
                  <th className="pb-1.5 font-normal">repo</th>
                  <th className="pb-1.5 text-right font-normal">worktree</th>
                  <th className="pb-1.5 text-right font-normal">clove</th>
                  <th className="pb-1.5 text-right font-normal">here</th>
                  <th className="pb-1.5 text-right font-normal">on the VM</th>
                </tr>
              </thead>
              <tbody>
                {rows.map(({ ci, vm }) => {
                  const g = ci.cells["git-worktree"];
                  const c = ci.cells.clove;
                  if (g.kind !== "ok" || c.kind !== "ok" || !g.r.ready_s || !c.r.ready_s)
                    return null;
                  const vmG = vm ? done(vm.cells["git-worktree"]) : null;
                  const vmC = vm ? done(vm.cells.clove) : null;
                  const partial = g.partial || c.partial;
                  return (
                    <tr key={ci.repo.id} className="border-t border-rule">
                      <td className="py-1.5 text-ink-2">
                        {ci.repo.id}
                        {partial && <span className="text-dim"> *</span>}
                      </td>
                      <td className="py-1.5 text-right text-muted">
                        {seconds(g.r.ready_s.median)}
                      </td>
                      <td className="py-1.5 text-right text-bottle">
                        {seconds(c.r.ready_s.median)}
                      </td>
                      <td className="py-1.5 text-right text-ink">
                        {times(g.r.ready_s.median / c.r.ready_s.median)}
                      </td>
                      <td className="py-1.5 text-right text-muted">
                        {vmG !== null && vmC !== null ? times(vmG / vmC) : "-"}
                      </td>
                    </tr>
                  );
                })}
              </tbody>
            </table>
            {rows.some(({ ci }) =>
              Object.values(ci.cells).some((c) => c.kind === "ok" && c.partial),
            ) && (
              <p className="mt-3 mb-0 font-mono text-[0.62rem] leading-[1.6] text-dim">
                * stopped at GitHub's 6 hour job limit, before every run was done: gtr took over an
                hour per worktree there.
              </p>
            )}
          </div>
        );
      })}
    </div>
  );
}

/* ---------------------------------------------------------------- page */

function Item({ children }: { children: ReactNode }) {
  return <li className="border-l-2 border-bottle/30 pl-4">{children}</li>;
}

export function Benchmarks() {
  const first = defaultOs();
  const summaries = { macos: summarize("macos"), linux: summarize("linux") };
  const generated = suite.generated_at.slice(0, 10);
  return (
    <>
      <Backdrop />
      <Nav />
      <div className="bench">
        {OSES.map((os) => (
          <input
            key={os}
            className="os-radio"
            type="radio"
            name="bench-os"
            id={`os-${os}`}
            defaultChecked={os === first}
            aria-label={OS_LABEL[os]}
          />
        ))}
        <header className="mx-auto max-w-[76rem] px-5 pt-10 sm:px-8 sm:pt-16">
          <Kicker>benchmarks</Kicker>
          <h1 className="mt-5 max-w-[17ch] text-[2.6rem] leading-[1.03] font-normal tracking-[-0.03em] sm:text-[4.2rem]">
            A ready worktree, on {suite.repos.length} real repos
          </h1>
          <p className="mt-6 max-w-[44rem] text-[1.12rem] leading-[1.55] text-ink-2">
            We timed how long it takes to get a new worktree ready to work in: dependencies
            installed, codegen and builds done, env files copied. clove against a plain{" "}
            {code("git worktree add")} plus setup, and four other worktree tools. Same machine, same
            setup script, warm caches, medians of repeated runs.
          </p>
          <Pending />
          <div className="mt-9 mb-5 flex flex-wrap items-center gap-4">
            <OsSwitch />
          </div>
          {OSES.map((os) => (
            <HeroStats key={os} os={os} s={summaries[os]} />
          ))}
        </header>
        <main>
          <Section
            id="time"
            kicker="time"
            title="Time to a ready worktree"
            copy={
              <>
                Each mark is one contender's median on one repo. The scale is logarithmic: each
                gridline is ten times the last. clove's time, on the right, includes the builds it
                leaves to run in the clone.
              </>
            }
            aside={<OsSwitch />}
          >
            <PlotCard metric="ready_s" title="seconds until ready, median" ids={TIME_IDS} />
          </Section>
          <Section
            id="disk"
            kicker="disk"
            title="New disk per worktree"
            copy={
              <>
                How much free space the volume lost once the worktree was ready. Copies that share
                blocks with the main checkout cost almost nothing. Other processes write to the same
                disk, so anything under 20 MB is noise.
              </>
            }
            aside={<OsSwitch />}
          >
            <PlotCard metric="disk_bytes" title="drop in free space, median" ids={DISK_IDS} />
          </Section>
          <Section
            id="repos"
            kicker="repo by repo"
            title="Every repo, every contender"
            copy={
              <>
                Why each repo is in the set, and each contender's median. The bar is the median; the
                thin line spans the middle half of the runs. Tools that can't run on a machine, runs
                that failed and runs still to come are marked as such.
              </>
            }
            aside={<OsSwitch />}
          >
            <RepoCards repos={suite.repos} />
          </Section>
          <Section
            id="contenders"
            kicker="contenders"
            title="What each tool does"
            copy={
              <>
                Every tool runs the same setup script, set up the way its docs recommend. The full
                configs are in each result file.
              </>
            }
          >
            <Contenders />
          </Section>
          <Section
            id="ci"
            kicker="cross-check"
            title="On GitHub's runners"
            copy={
              <>
                The same suite on GitHub Actions, on fewer repos. These runners are small shared
                VMs, slower and noisier than the VMs above. The last column is the same speed-up
                measured on the VM, for comparison.
              </>
            }
          >
            <CrossCheck />
          </Section>
          <Section
            id="releases"
            kicker="release history"
            title="clove, release by release"
            copy={
              <>
                Each release's own CLI, timed on the same synthetic monorepo: 36,000 tracked files,
                100,000 ignored ones and a uv project. A smaller repo is below it. Every new release
                is added when it ships, to catch slowdowns early. The switch at the top picks macOS
                or Linux; Linux runs in a Lima VM.
              </>
            }
          >
            <Releases />
          </Section>
          <Section
            id="method"
            kicker="method"
            title="How it was measured"
            copy={
              <>
                The short version. Every rule and config is in{" "}
                <a className="text-bottle" href="/docs/benchmarks/">
                  the benchmarks doc
                </a>
                .
              </>
            }
          >
            <ul className="m-0 grid max-w-[46rem] list-none gap-4 p-0 text-[0.98rem] leading-[1.55] text-ink-2">
              <Item>
                The clock starts before the tool's create command and stops when the worktree is
                ready: on a new branch, env files copied, dependencies installed, codegen and the
                builds the repo's contributing guide runs before work done. A quick check then
                proves the worktree works; a run that fails it doesn't count.
              </Item>
              <Item>
                Every contender runs the same setup script. Package caches are warmed first, so
                downloads aren't timed.
              </Item>
              <Item>
                One warm-up, then 7 timed runs per contender (3 for zed). The order rotates each
                round, so machine noise spreads over every tool.
              </Item>
              <Item>
                {code("clove init")} builds the golden image once per repo, and again when a
                lockfile changes. Its time and disk are on each repo card, not in the charts.
              </Item>
              <Item>The VMs run on one Mac. Your machine will give other absolute times.</Item>
            </ul>
            <p className="mt-8 font-mono text-[0.7rem] leading-[1.8] text-dim">
              data {generated}:{" "}
              <a
                className="text-muted hover:text-ink"
                href={`${REPO}/blob/main/site/src/data/bench-suite.json`}
              >
                bench-suite.json
              </a>{" "}
              · harness:{" "}
              <a className="text-muted hover:text-ink" href={`${REPO}/tree/main/scripts/bench`}>
                scripts/bench
              </a>{" "}
              · raw results:{" "}
              <a
                className="text-muted hover:text-ink"
                href={`${REPO}/tree/main/scripts/bench/results`}
              >
                scripts/bench/results
              </a>
            </p>
          </Section>
        </main>
      </div>
      <footer className="pt-8 pb-14">
        <FooterLinks />
      </footer>
    </>
  );
}
