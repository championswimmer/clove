// Adds release bench results (bench-release.mjs output, one file per job,
// workload and OS) to src/data/bench-history.json, the per-release history the
// /benchmarks/ page charts: one section per OS (macos, linux) and workload.
// The bench workflow and scripts/bench-mini.sh run it.
//
//   node scripts/bench-history.mjs add job-0.json job-1.json ... \
//     --runner macos-26 [--run <actions run url>] [--reset] [--file F]
//
// A release in the files replaces its entry; --reset starts over each OS the
// files hold. Reports without an `os` are macOS ones (before Linux runs).
// new and rm: the median of every timed cycle of every job, p25 and p75 over
// the same cycles. init runs once per job: its stats are across jobs.
import { readFile, writeFile } from "node:fs/promises";

const DEFAULT_FILE = new URL("../src/data/bench-history.json", import.meta.url);

function flag(args, name, fallback) {
  const i = args.indexOf(`--${name}`);
  if (i < 0) {
    if (fallback === undefined) throw new Error(`--${name} is required`);
    return fallback;
  }
  return args[i + 1];
}

/** "0.1.9" < "0.1.10"; prereleases sort before their release. */
function semver(a, b) {
  const parse = (v) => {
    const [core, pre = ""] = v.split("-");
    return [...core.split(".").map(Number), pre];
  };
  const [x, y] = [parse(a), parse(b)];
  for (let i = 0; i < 3; i++) if (x[i] !== y[i]) return x[i] - y[i];
  if (x[3] === y[3]) return 0;
  if (!x[3]) return 1;
  if (!y[3]) return -1;
  return x[3] < y[3] ? -1 : 1;
}

const round = (ms) => Math.round(ms * 10) / 10;

function push(lists, k, v) {
  if (!lists[k]) lists[k] = [];
  lists[k].push(v);
}

function quantile(sorted, q) {
  const i = (sorted.length - 1) * q;
  const lo = Math.floor(i);
  return sorted[lo] + (sorted[Math.min(lo + 1, sorted.length - 1)] - sorted[lo]) * (i - lo);
}

function stats(samples) {
  const s = [...samples].sort((a, b) => a - b);
  return {
    median: round(quantile(s, 0.5)),
    p25: round(quantile(s, 0.25)),
    p75: round(quantile(s, 0.75)),
    n: s.length,
  };
}

/** Per mode: new and rm over all cycles, each job's new median, and the
 * median of each step clove reported for new. */
function mode(runs) {
  const steps = {};
  for (const r of runs)
    for (const row of r.steps) for (const [k, v] of Object.entries(row)) push(steps, k, v);
  const out = {
    new: stats(runs.flatMap((r) => r.new_ms)),
    rm: stats(runs.flatMap((r) => r.rm_ms)),
    job_medians: runs.map((r) => stats(r.new_ms).median),
    steps: Object.fromEntries(Object.entries(steps).map(([k, v]) => [k, stats(v).median])),
  };
  const missed = runs.reduce((a, r) => a + (r.missed_spare ?? 0), 0);
  if (missed) out.missed_spare = missed;
  const failed = runs.flatMap((r) => r.failed_steps ?? []);
  if (failed.length) out.failed_steps = [...new Set(failed)];
  return out;
}

async function add(args) {
  const valued = new Set(["--runner", "--run", "--file"]);
  const files = args.filter((a, i) => !a.startsWith("--") && !valued.has(args[i - 1]));
  if (!files.length) throw new Error("usage: bench-history.mjs add <job.json>... --runner R");
  const FILE = flag(args, "file", DEFAULT_FILE);
  const reports = [];
  for (const f of files) {
    const r = JSON.parse(await readFile(f, "utf8"));
    if (r.bench !== "clove-release") throw new Error(`${f}: not a bench-release.mjs report`);
    reports.push(r);
  }
  const runner = flag(args, "runner");
  const run = flag(args, "run", null);

  let history = { platforms: {} };
  try {
    const old = JSON.parse(await readFile(FILE, "utf8"));
    if (old.platforms) history = old;
    else if (old.workloads) history = { platforms: { macos: { workloads: old.workloads } } };
  } catch (e) {
    if (e.code !== "ENOENT") throw e;
  }
  const byOs = Map.groupBy(reports, (r) => r.os ?? "macos");
  for (const [os, reps] of byOs) {
    if (args.includes("--reset") || !history.platforms[os])
      history.platforms[os] = { workloads: {} };
    for (const [workload, group] of Map.groupBy(reps, (r) => r.workload ?? "small"))
      addWorkload(history.platforms[os].workloads, os, workload, group, runner, run);
  }
  await writeFile(FILE, `${JSON.stringify(history, null, 2)}\n`);
}

function addWorkload(workloads, os, workload, group, runner, run) {
  workloads[workload] ??= { method: null, releases: [], skipped: [] };
  const w = workloads[workload];
  const r0 = group[0];
  w.method = {
    ...r0.params,
    runner,
    machine: r0.machine,
    ...(r0.vm ? { vm: r0.vm, host: r0.host ?? null } : {}),
    git: r0.git ?? "the runner's default",
  };
  const versions = [...new Set(group.flatMap((r) => r.releases.map((x) => x.version)))];
  for (const tag of versions) addRelease(w, group, tag, runner, run);
  w.releases.sort((a, b) => semver(a.version, b.version));
  w.skipped.sort((a, b) => semver(a.version, b.version));
  for (const h of w.releases.filter((h) => versions.includes(`v${h.version}`))) {
    console.log(
      `${os} ${workload} ${h.version}: new ${h.cold.new.median} ms cold` +
        (h.spare ? `, ${h.spare.new.median} ms spare` : "") +
        (h.moved ? `, ${h.moved.new.median} ms moved` : "") +
        `; init ${h.init.median} ms (${h.jobs} jobs, ${h.cold.new.n} cycles)`,
    );
  }
  for (const s of w.skipped) console.log(`${os} ${workload} ${s.version}: skipped, ${s.reason}`);
}

function addRelease(w, reports, tag, runner, run) {
  const version = tag.replace(/^v/, "");
  const rows = reports.flatMap((r) => r.releases.filter((x) => x.version === tag));
  const ok = rows.filter((x) => x.cold?.new_ms?.length);
  w.releases = w.releases.filter((h) => h.version !== version);
  w.skipped = w.skipped.filter((h) => h.version !== version);
  if (!ok.length) {
    const why = rows.find((x) => x.skipped)?.skipped ?? rows.find((x) => x.error)?.error;
    w.skipped.push({ version, reason: (why ?? "no results").split("\n")[0] });
    return;
  }
  const some = (key) => {
    const runs = ok.filter((x) => x[key]?.new_ms?.length).map((x) => x[key]);
    return runs.length ? mode(runs) : null;
  };
  const failed = rows.filter((x) => x.error);
  const initSteps = {};
  for (const x of ok)
    for (const [k, v] of Object.entries(x.init_steps ?? {})) push(initSteps, k, v);
  w.releases.push({
    version,
    date: ok.find((x) => x.published)?.published ?? null,
    runner,
    run,
    jobs: ok.length,
    ...(failed.length ? { failed_jobs: failed.length, error: failed[0].error.split("\n")[0] } : {}),
    // One init per job: its stats are across jobs.
    init: {
      ...stats(ok.map((x) => x.init_ms)),
      steps: Object.fromEntries(Object.entries(initSteps).map(([k, v]) => [k, stats(v).median])),
    },
    cold: some("cold"),
    spare: some("spare"),
    ...(ok.some((x) => x.moved) ? { moved: some("moved") } : {}),
  });
}

const [cmd, ...rest] = process.argv.slice(2);
if (cmd === "add") await add(rest);
else {
  console.error(
    "usage: bench-history.mjs add <job.json>... --runner R [--run URL] [--reset] [--file F]",
  );
  process.exit(1);
}
