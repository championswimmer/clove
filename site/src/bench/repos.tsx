// One card per repo: why it's here, its toolchains, every contender's median
// with its spread, what failed or can't run, and the one-time costs.
import type { ReactNode } from "react";
import { delay, Marker, RepoMark, ToolchainMark } from "./charts";
import {
  byOs,
  bytes,
  type Cell,
  done,
  fastestOther,
  machineLine,
  OSES,
  type Os,
  type Repo,
  type RepoRun,
  STYLE,
  seconds,
  TOOL_ORDER,
  toolById,
  verdict,
} from "./data";

const code = (s: string) => <code className="font-mono text-[0.92em] text-ink">{s}</code>;

/** Why clove is slower on a repo, when we know. */
const SLOWER: Record<string, ReactNode> = {
  zed: (
    <>
      clove is slower here because cargo rebuilds some crates in every clone. Their build outputs
      record paths into the golden image, so cargo sees them as out of date. This is a known clove
      issue and we're working on it.
    </>
  ),
};

/** What's worth saying next to the numbers, from the numbers. */
function notes(run: RepoRun): ReactNode[] {
  const out: ReactNode[] = [];
  const clove = done(run.cells.clove);
  const best = fastestOther(run);
  const after = run.repo.after_new;
  if (clove !== null && after.length && clove > 2) {
    out.push(
      <>
        clove leaves{" "}
        {after.map((a, i) => (
          <span key={a}>
            {i ? ", " : ""}
            {code(a)}
          </span>
        ))}{" "}
        to run in the clone, so it's in clove's time, and it takes most of it.
      </>,
    );
  }
  if (clove !== null && best && verdict(clove, best.v) === "even") {
    out.push(
      <>
        {toolById.get(best.id)?.label ?? best.id} took {seconds(best.v)} and clove {seconds(clove)}.
        Within 5%, so call it a tie.
      </>,
    );
  }
  if (clove !== null && best && verdict(clove, best.v) === "slower") {
    out.push(
      <>
        {toolById.get(best.id)?.label ?? best.id} is faster here: {seconds(best.v)} against{" "}
        {seconds(clove)} for clove.
      </>,
    );
    if (SLOWER[run.repo.id]) out.push(SLOWER[run.repo.id]);
  }
  return out;
}

function Status({ c }: { c: Cell }) {
  if (c.kind === "unsupported")
    return (
      <span className="text-dim">
        <span className="text-muted">can't run here.</span> {c.reason}
      </span>
    );
  if (c.kind === "failed")
    return (
      <span className="text-dim">
        <span className="text-red">failed in all {c.r.runs} runs.</span>{" "}
        {c.error && <code className="break-all">{c.error}</code>}
      </span>
    );
  return <span className="text-dim">not run yet</span>;
}

function ToolRows({ run }: { run: RepoRun }) {
  const ids = TOOL_ORDER.filter(
    (id) => !(run.cells[id].kind === "unsupported" && id === "clove-spare"),
  );
  const top = Math.max(
    ...ids.map((id) => {
      const c = run.cells[id];
      return c.kind === "ok" ? (c.r.ready_s?.p75 ?? 0) : 0;
    }),
    0.001,
  );
  const pct = (v: number) => `${Math.min((v / top) * 100, 100)}%`;
  return (
    <table className="mt-4 w-full border-collapse font-mono text-[0.72rem]">
      <caption className="sr-only">
        {run.repo.id}: time to a ready worktree and new disk, per contender
      </caption>
      <thead>
        <tr className="text-left text-[0.62rem] text-dim">
          <th className="pb-1.5 font-normal">contender</th>
          <th className="pb-1.5 font-normal">
            <span className="sr-only">bar</span>
          </th>
          <th className="pb-1.5 text-right font-normal">ready</th>
          <th className="pb-1.5 pl-3 text-right font-normal">disk</th>
        </tr>
      </thead>
      <tbody>
        {ids.map((id) => {
          const c = run.cells[id];
          const s = STYLE[id];
          const isClove = id === "clove" || id === "clove-spare";
          return (
            <tr key={id} className="border-t border-rule align-middle">
              <th scope="row" className="py-[0.45rem] pr-3 text-left font-normal">
                <span
                  className={`inline-flex items-center gap-1.5 whitespace-nowrap ${isClove ? "text-ink" : "text-ink-2"}`}
                >
                  <Marker shape={s.shape} color={s.color} size={10} />
                  {s.short}
                </span>
              </th>
              {c.kind === "ok" && c.r.ready_s ? (
                <>
                  <td className="w-full py-[0.45rem] pr-3">
                    <span
                      className="spread"
                      title={`middle half of ${c.r.ready_s.n} runs: ${seconds(c.r.ready_s.p25)} to ${seconds(c.r.ready_s.p75)}`}
                    >
                      <i
                        className="bar"
                        style={{
                          width: pct(c.r.ready_s.median),
                          background: s.color,
                          opacity: isClove ? 1 : 0.7,
                        }}
                      />
                      <i
                        className="whisker"
                        style={{
                          left: pct(c.r.ready_s.p25),
                          width: `calc(${pct(c.r.ready_s.p75)} - ${pct(c.r.ready_s.p25)})`,
                        }}
                      />
                    </span>
                  </td>
                  <td
                    className={`py-[0.45rem] text-right whitespace-nowrap ${id === "clove" ? "text-bottle" : "text-ink-2"}`}
                  >
                    {seconds(c.r.ready_s.median)}
                    {c.partial ? (
                      <span className="block text-[0.6rem] text-dim">
                        {c.r.ready_s.n} {c.r.ready_s.n === 1 ? "run" : "runs"} so far
                      </span>
                    ) : c.r.failed > 0 ? (
                      <span className="block text-[0.6rem] text-red">
                        {c.r.failed} of {c.r.runs} failed
                      </span>
                    ) : null}
                  </td>
                  <td className="py-[0.45rem] pl-3 text-right whitespace-nowrap text-muted">
                    {c.r.disk_bytes ? bytes(c.r.disk_bytes.median) : "-"}
                  </td>
                </>
              ) : (
                <td colSpan={3} className="py-[0.45rem] text-[0.68rem] leading-[1.45]">
                  <Status c={c} />
                </td>
              )}
            </tr>
          );
        })}
      </tbody>
    </table>
  );
}

function OneTime({ run }: { run: RepoRun }) {
  const o = run.oneTime;
  if (!o) return null;
  const items: string[] = [];
  if (o.clove_init_s !== null)
    items.push(
      `clove init ${seconds(o.clove_init_s)}${o.clove_init_disk_bytes !== null ? `, ${bytes(o.clove_init_disk_bytes)}` : ""}`,
    );
  else items.push("clove init not recorded");
  if (o.rift_init_s !== null && run.cells.rift.kind !== "unsupported")
    items.push(`rift init ${seconds(o.rift_init_s)}`);
  if (o.main_setup_s !== null) items.push(`main checkout setup ${seconds(o.main_setup_s)}`);
  return (
    <p className="mt-3 mb-0 font-mono text-[0.66rem] leading-[1.7] text-muted">
      <span className="text-dim">once per repo: </span>
      {items.join(" · ")}
    </p>
  );
}

function RunFacts({ run }: { run: RepoRun }) {
  const plan = run.oneTime?.plan;
  const counts = new Set(
    Object.values(run.cells)
      .filter((c): c is Extract<Cell, { kind: "ok" }> => c.kind === "ok" && !c.partial)
      .map((c) => c.r.runs),
  );
  const runs = counts.size === 1 ? [...counts][0] : plan?.runs;
  return (
    <p className="mt-1 mb-0 font-mono text-[0.66rem] leading-[1.7] text-dim">
      {run.machine ? machineLine(run.machine) : "no machine yet"}
      {runs ? ` · ${runs} runs` : ""}
      {plan?.warmup ? ` + ${plan.warmup} warm-up` : ""}
      {plan?.runs_reason ? `; ${plan.runs_reason}` : ""}
    </p>
  );
}

/** Three parts, always: table, facts, notes. On wide screens each is a row of
 * the card's subgrid, so the parts line up across a row of cards. */
function OsBlock({ run, os }: { run: RepoRun; os: Os }) {
  const any = Object.values(run.cells).some((c) => c.kind !== "pending");
  return (
    <div data-os={os} className="os-block">
      <div>
        {any ? (
          <ToolRows run={run} />
        ) : (
          <p className="mt-4 mb-0 rounded-lg border border-dashed border-rule px-4 py-3 font-mono text-[0.72rem] text-dim">
            Not run on this platform yet.
          </p>
        )}
      </div>
      <div>
        {any && (
          <>
            <OneTime run={run} />
            <RunFacts run={run} />
          </>
        )}
      </div>
      <div>
        {any &&
          notes(run).map((n, i) => (
            <p
              // biome-ignore lint/suspicious/noArrayIndexKey: fixed list, never reordered
              key={i}
              className="mt-3 mb-0 border-l-2 border-peel/50 pl-3 text-[0.85rem] leading-[1.45] text-ink-2"
            >
              {n}
            </p>
          ))}
      </div>
    </div>
  );
}

function Setup({ repo }: { repo: Repo }) {
  const dropped = Object.entries(repo.dropped);
  return (
    <details className="setup font-mono text-[0.68rem] text-muted">
      <summary className="cursor-pointer text-dim hover:text-ink-2">what setup runs</summary>
      <div className="mt-2 grid gap-1.5 leading-[1.6]">
        <p className="m-0">
          <span className="text-dim">steps: </span>
          {repo.steps.join(", ")}
          {repo.after_new.length ? (
            <>
              <span className="text-dim">; then in the clone: </span>
              {repo.after_new.join(", ")}
            </>
          ) : null}
        </p>
        {dropped.length > 0 && (
          <ul className="m-0 list-none p-0">
            {dropped.map(([k, why]) => (
              <li key={k}>
                <span className="text-dim">dropped </span>
                {k}: {why}
              </li>
            ))}
          </ul>
        )}
        <p className="m-0 break-words">
          <span className="text-dim">ready check: </span>
          {repo.check}
        </p>
        <p className="m-0">
          <span className="text-dim">commit: </span>
          <a className="text-muted hover:text-ink" href={`${repo.url}/tree/${repo.commit}`}>
            {repo.commit.slice(0, 10)}
          </a>
        </p>
      </div>
    </details>
  );
}

function RepoCard({ repo, i }: { repo: Repo; i: number }) {
  const slug = repo.url.replace("https://github.com/", "");
  return (
    <article
      id={`repo-${repo.id}`}
      data-reveal
      style={delay((i % 2) * 80)}
      className="repo-card glass min-w-0 scroll-mt-24 px-5 py-5 sm:px-6"
    >
      <header className="flex flex-wrap items-baseline justify-between gap-x-3 gap-y-1">
        <h3 className="m-0 text-[1.25rem] font-normal">
          <a
            href={repo.url}
            className="inline-flex items-center gap-2.5 text-ink no-underline hover:text-bottle"
          >
            <RepoMark id={repo.id} size={18} />
            {repo.id}
          </a>
        </h3>
        <span className="font-mono text-[0.66rem] text-dim">
          {slug} · {repo.tracked_files.toLocaleString("en-US")} files
        </span>
      </header>
      <p className="mt-2 mb-0 text-[0.92rem] leading-[1.5] text-ink-2">
        {repo.why.replace(/`/g, "")}
      </p>
      <ul className="m-0 mt-3 flex list-none flex-wrap gap-1.5 p-0">
        {repo.toolchains.map((t) => (
          <li
            key={t}
            className="inline-flex items-center gap-1.5 rounded border border-rule px-1.5 py-0.5 font-mono text-[0.66rem] text-muted"
          >
            <ToolchainMark name={t} />
            {t}
          </li>
        ))}
      </ul>
      {OSES.map((os) => (
        <OsBlock key={os} os={os} run={byOs[os].find((r) => r.repo.id === repo.id) as RepoRun} />
      ))}
      <Setup repo={repo} />
    </article>
  );
}

export function RepoCards({ repos }: { repos: Repo[] }) {
  return (
    <div className="repo-grid grid gap-4 lg:grid-cols-2">
      {repos.map((r, i) => (
        <RepoCard key={r.id} repo={r} i={i} />
      ))}
    </div>
  );
}
