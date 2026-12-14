// Times released clove CLIs from the outside, the same way for every release:
// on one synthetic repo, `clove init` once, then cycles of `clove new <branch>`
// and `clove rm <clone>`, wall clock around each command. Cold (spare off),
// with a spare for releases that have one (v0.1.25 on, macOS), refilled untimed
// between cycles, and (mono workload) cold again after the base moved past the
// golden image. The bench workflow runs it on macOS runners, and
// scripts/bench-mini.sh on a dedicated Mac and in a Linux VM on it; its output
// goes to bench-history.mjs.
//
//   node scripts/bench-release.mjs --tags "v0.1.0 v0.1.34" [--local NAME=PATH]
//     [--workload mono|small] [--job 0 --jobs 1 --per 1] [--cycles 10]
//     [--warmup 1] [--out bench-release.json]
//   node scripts/bench-release.mjs --machine    # this machine's description
//
// Workloads:
//   small  bench_new's repo: 5,000 tracked files, 20,000 ignored; explicit
//          steps; git as found on the PATH.
//   mono   a monorepo-sized one (~10 min per release with 10 cycles): 36,000 tracked files in a deep tree of mixed
//          sizes, 100,000 ignored under node_modules, and a uv project with
//          three editable packages that each release sets up with its own
//          detected uv step; git is /usr/bin/git: on macOS the Xcode
//          launcher, on Linux the distro's git.
//
// With --per R, each release runs in R of the --jobs N jobs, spread so each job
// gets about the same number. Each job shuffles its releases (seeded by --job),
// so no version is always first or last on its runner. Needs `gh`, git, uv
// (mono), and macOS or Linux (btrfs-progs and passwordless sudo, which
// releases use to mount their btrfs image); without a gh login it downloads
// through GitHub's public API instead. Never run it on a machine you care
// about: it mounts and ejects disk images.
//
// In a VM, CLOVE_BENCH_VM (e.g. "Lima") and CLOVE_BENCH_HOST (the host's
// --machine) go in the report, to describe where it ran.
import { execFileSync, spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";

const OS = process.platform === "darwin" ? "macos" : "linux";
const ARCH = process.arch === "arm64" ? "aarch64" : "x86_64";
const TARGET = OS === "macos" ? `${ARCH}-apple-darwin` : `${ARCH}-unknown-linux-gnu`;

function flag(name, fallback) {
  const i = process.argv.indexOf(`--${name}`);
  return i < 0 ? fallback : process.argv[i + 1];
}
const flags = (name) =>
  process.argv.flatMap((a, i) => (a === `--${name}` ? [process.argv[i + 1]] : []));

if (process.argv.includes("--machine")) {
  console.log(machine());
  process.exit(0);
}

const workload = flag("workload", "small");
if (!["small", "mono"].includes(workload)) throw new Error(`--workload: small or mono`);
const job = Number(flag("job", "0"));
const jobs = Number(flag("jobs", "1"));
const per = Math.min(Number(flag("per", String(jobs))), jobs);
const cycles = Number(flag("cycles", "10"));
const warmup = Number(flag("warmup", "1"));
const out = path.resolve(flag("out", "bench-release.json"));
const allTags = (flag("tags", "") ?? "").split(/[\s,]+/).filter(Boolean);
const locals = flags("local").map((s) => {
  const [name, bin] = s.split("=");
  return { name, bin: path.resolve(bin) };
});
const work = fs.realpathSync(
  fs.mkdtempSync(path.join(process.env.RUNNER_TEMP ?? "/tmp", "clove-rel-")),
);

const ms = (t0) => Number(process.hrtime.bigint() - t0) / 1e6;
const sleep = (n) => Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, n);
const log = (s) => console.error(`[job ${job}] ${s}`);
const tail = (s, n = 1500) => (s.length > n ? `...${s.slice(-n)}` : s);
const round = (v) => Math.round(v * 10) / 10;

function sh(cmd, args, opts = {}) {
  return execFileSync(cmd, args, {
    encoding: "utf8",
    stdio: ["ignore", "pipe", "pipe"],
    maxBuffer: 64 << 20,
    ...opts,
  });
}

function prng(seed) {
  let a = seed >>> 0;
  return () => {
    a = (a + 0x6d2b79f5) >>> 0;
    let t = a;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

function shuffle(xs, seed) {
  const rnd = prng(seed);
  const r = [...xs];
  for (let i = r.length - 1; i > 0; i--) {
    const j = Math.floor(rnd() * (i + 1));
    [r[i], r[j]] = [r[j], r[i]];
  }
  return r;
}

/** Release k runs in jobs k, k+s, k+2s... (mod N): R jobs each, spread evenly. */
const mine = (k) => {
  const step = Math.max(1, Math.floor(jobs / per));
  return Array.from({ length: per }, (_, r) => (k + r * step) % jobs).includes(job);
};
const tags = allTags.filter((_, k) => mine(k));

function machine() {
  const q = (cmd, args) => {
    try {
      return sh(cmd, args).trim();
    } catch {
      return null;
    }
  };
  if (OS === "linux") {
    const distro = fs
      .readFileSync("/etc/os-release", "utf8")
      .match(/^PRETTY_NAME="?([^"\n]*)/m)?.[1];
    return [
      distro,
      `kernel ${os.release()}`,
      `${os.availableParallelism()} CPUs`,
      `${Math.round(os.totalmem() / 2 ** 30)} GB`,
    ]
      .filter(Boolean)
      .join(", ");
  }
  const mem = q("sysctl", ["-n", "hw.memsize"]);
  const ver = q("sw_vers", ["-productVersion"]);
  return [
    q("sysctl", ["-n", "hw.model"]),
    q("sysctl", ["-n", "machdep.cpu.brand_string"]),
    mem && `${Number(BigInt(mem) >> 30n)} GB`,
    ver && `macOS ${ver}`,
  ]
    .filter(Boolean)
    .join(", ");
}

/* ------------------------------------------------------------- fixtures */

const BASE_ENV = {
  GIT_CONFIG_GLOBAL: "/dev/null",
  GIT_DISCOVERY_ACROSS_FILESYSTEM: "1",
  GIT_AUTHOR_NAME: "bench",
  GIT_AUTHOR_EMAIL: "bench@localhost",
  GIT_COMMITTER_NAME: "bench",
  GIT_COMMITTER_EMAIL: "bench@localhost",
  UV_PYTHON: "3.12",
  UV_CACHE_DIR: path.join(work, "uv-cache"),
  UV_NO_PROGRESS: "1",
};

/** mono: /usr/bin first, so `git` is the Xcode launcher macOS ships (the
 * distro's git on Linux); uv after it. */
function benchPath() {
  const rest = (process.env.PATH ?? "").split(":");
  if (workload !== "mono") return rest.join(":");
  const uv = sh("sh", ["-c", "command -v uv"]).trim();
  return ["/usr/bin", "/bin", "/usr/sbin", "/sbin", path.dirname(uv), ...rest].join(":");
}
const PATH = benchPath();
const env0 = { ...process.env, ...BASE_ENV, PATH };

// bench_new's tree: `n` files in 64 dirs, sizes 10 B to 0.5 KB.
function smallTree(dir, n, ext) {
  for (let i = 0; i < n; i++) {
    const d = path.join(dir, `d${String(i % 64).padStart(2, "0")}`);
    if (i < 64) fs.mkdirSync(d, { recursive: true });
    fs.writeFileSync(
      path.join(d, `f${String(i).padStart(6, "0")}.${ext}`),
      `// file ${i}\n${"x".repeat(i % 512)}\n`,
    );
  }
}

const FILLER = "const value = compute(input, options); // lorem ipsum dolor sit amet\n".repeat(
  2048,
);

// A monorepo-like tree: projects under a few top dirs, 1 to 6 levels below
// each, sizes log-uniform from 200 B to 25 KB.
function deepTree(dir, n, seed, tops, exts) {
  const rnd = prng(seed);
  const segs = ["src", "lib", "components", "utils", "api", "core", "internal", "views", "hooks"];
  const made = new Set();
  for (let i = 0; i < n; i++) {
    const top = tops[i % tops.length];
    const proj = `p${String(Math.floor(rnd() * 60)).padStart(2, "0")}`;
    const depth = 1 + Math.floor(rnd() * 6);
    const parts = [top, proj];
    for (let j = 0; j < depth; j++) parts.push(`${segs[Math.floor(rnd() * segs.length)]}${j}`);
    const d = path.join(dir, ...parts);
    if (!made.has(d)) {
      fs.mkdirSync(d, { recursive: true });
      made.add(d);
    }
    const size = Math.floor(200 * 2 ** (rnd() * 7));
    const ext = exts[Math.floor(rnd() * exts.length)];
    fs.writeFileSync(path.join(d, `f${i}.${ext}`), `// ${i}\n${FILLER.slice(0, size)}`);
  }
}

function git(cwd, script) {
  sh("sh", ["-c", script], { cwd, env: env0 });
}

function uvProject(seed) {
  const libs = ["liba", "libb", "libc"];
  fs.writeFileSync(
    path.join(seed, "pyproject.toml"),
    `[project]
name = "app"
version = "0.1.0"
requires-python = ">=3.10"
dependencies = [${libs.map((l) => `"${l}"`).join(", ")}]

[tool.uv.sources]
${libs.map((l) => `${l} = { path = "pylibs/${l}", editable = true }`).join("\n")}
`,
  );
  for (const l of libs) {
    const d = path.join(seed, "pylibs", l);
    fs.mkdirSync(path.join(d, "src", l), { recursive: true });
    fs.writeFileSync(
      path.join(d, "pyproject.toml"),
      `[project]
name = "${l}"
version = "0.1.0"
requires-python = ">=3.10"

[build-system]
requires = ["setuptools>=61"]
build-backend = "setuptools.build_meta"
`,
    );
    fs.writeFileSync(path.join(d, "src", l, "__init__.py"), `NAME = "${l}"\n`);
  }
  sh("uv", ["lock"], { cwd: seed, env: env0 });
  // Fills the uv cache (setuptools, Python) before any timed run.
  sh("uv", ["sync", "--frozen"], { cwd: seed, env: env0 });
  fs.rmSync(path.join(seed, ".venv"), { recursive: true, force: true });
}

function fixture() {
  const root = path.join(work, "fixture");
  const template = path.join(root, "node_modules-template");
  const remote = path.join(root, "remote.git");
  const seed = path.join(root, "seed");
  git(work, `git init -q --bare -b main ${remote} && git clone -q ${remote} ${seed}`);
  let config;
  if (workload === "small") {
    smallTree(template, 20000, "js");
    smallTree(path.join(seed, "src"), 5000, "ts");
    fs.writeFileSync(path.join(seed, "package-lock.json"), "{}\n");
    fs.writeFileSync(path.join(seed, ".gitignore"), "node_modules/\n.env\n.bench-env\n");
    config = `image_size = "4G"
[refresh]
auto = false
[[step]]
name = "deps"
warm = "cp -R ${template} node_modules"
setup = "rm -rf node_modules && cp -R ${template} node_modules"
watch = ["package-lock.json"]
[[step]]
name = "env"
setup = "echo ok > .bench-env"
`;
  } else {
    deepTree(template, 100000, 7, ["pkgs", "@scope"], ["js", "js", "js", "d.ts", "json", "map"]);
    deepTree(
      seed,
      36000,
      42,
      ["apps", "packages", "services", "libs", "tools"],
      ["ts", "tsx", "js", "json", "md", "py", "go", "css"],
    );
    // No npm/pnpm lockfile, so no release detects a node step: node_modules
    // comes from the add_step below; uv.lock is detected by each release.
    fs.writeFileSync(path.join(seed, "deps.lock"), "{}\n");
    fs.writeFileSync(
      path.join(seed, ".gitignore"),
      "node_modules/\n.venv/\n.env\n.bench-env\n*.egg-info/\n__pycache__/\n",
    );
    uvProject(seed);
    config = `image_size = "16G"
[refresh]
auto = false
[[add_step]]
name = "deps"
warm = "cp -R ${template} node_modules"
setup = "rm -rf node_modules && cp -R ${template} node_modules"
watch = ["deps.lock"]
[[add_step]]
name = "env"
setup = "echo ok > .bench-env"
`;
  }
  fs.writeFileSync(path.join(seed, ".clove.toml"), config);
  git(seed, "git add -A && git commit -qm init && git push -q origin main");
  return remote;
}

/* ------------------------------------------------------------ binaries */

const REPO = process.env.GH_REPO ?? "pierre-borckmans/clove";
const ghReady = spawnSync("gh", ["auth", "status"], { stdio: "ignore" }).status === 0;

/** The release's date and assets: through gh when it is logged in, else
 * GitHub's public API, so a bench machine needs no token. */
function release(tag) {
  if (ghReady) {
    const view = spawnSync(
      "gh",
      ["release", "view", tag, "-R", REPO, "--json", "publishedAt,assets"],
      { encoding: "utf8" },
    );
    if (view.status !== 0 && /not found/i.test(view.stderr)) return null;
    return JSON.parse(view.stdout);
  }
  const res = spawnSync(
    "curl",
    ["-fsSL", "-w", "\n%{http_code}", `https://api.github.com/repos/${REPO}/releases/tags/${tag}`],
    { encoding: "utf8" },
  );
  const code = res.stdout.trim().split("\n").pop();
  if (code === "404") return null;
  if (res.status !== 0) throw new Error(`GitHub API ${code}: ${res.stderr.trim()}`);
  const r = JSON.parse(res.stdout.slice(0, res.stdout.lastIndexOf("\n")));
  return {
    publishedAt: r.published_at,
    assets: r.assets.map((a) => ({ name: a.name, url: a.browser_download_url })),
  };
}

function download(tag) {
  const meta = release(tag);
  if (!meta) return { skipped: "tag without a release" };
  const asset = meta.assets.find((a) => a.name === `clove-${tag}-${TARGET}.tar.gz`);
  if (!asset) return { skipped: `no ${TARGET} release asset` };
  const dir = path.join(work, "bin", tag);
  fs.mkdirSync(dir, { recursive: true });
  if (ghReady) sh("gh", ["release", "download", tag, "-R", REPO, "-p", asset.name, "-D", dir]);
  else sh("curl", ["-fsSL", "-o", path.join(dir, asset.name), asset.url]);
  sh("tar", ["xzf", path.join(dir, asset.name), "-C", dir]);
  const bin = sh("find", [dir, "-type", "f", "-name", "clove", "-perm", "-u+x"])
    .split("\n")
    .find(Boolean);
  if (!bin) return { skipped: `no clove binary in ${asset.name}` };
  return { bin, published: meta.publishedAt.slice(0, 10) };
}

/* --------------------------------------------------------------- bench */

function cloveEnv(dir) {
  const env = { ...env0 };
  // Shell integration and a person's settings stay out of it.
  for (const k of Object.keys(env)) if (k.startsWith("CLOVE_")) delete env[k];
  return {
    ...env,
    CLOVE_HOME: path.join(dir, "state"),
    CLOVE_CLONE_ROOT: path.join(dir, "clones"),
    CLOVE_CONFIG: path.join(dir, "config.toml"),
    // Each is read only by the releases that have it.
    CLOVE_NO_SERVICE: "1",
    CLOVE_NO_AUTO_REFRESH: "1",
    CLOVE_NO_UPDATE_CHECK: "1",
    CLOVE_NO_AGENT_HOOKS: "1",
    CLOVE_NO_AGENT_UPDATE: "1",
    NO_COLOR: "1",
  };
}

/** Ejects every image clove attached under `dir`, mounted or not. */
function eject(dir) {
  if (OS === "linux") return detachLoops(dir);
  for (const line of sh("mount", []).split("\n")) {
    const m = line.match(/^(\S+) on (.+) \(/);
    if (m?.[2].startsWith(dir)) spawnSync("diskutil", ["unmount", "force", m[2]]);
  }
  for (const block of sh("hdiutil", ["info"]).split(/^=+$/m)) {
    const img = block.match(/^image-path\s*:\s*(.+)$/m)?.[1]?.trim();
    const dev = block.match(/^(\/dev\/disk\d+)\b/m)?.[1];
    if (img?.startsWith(dir) && dev) spawnSync("hdiutil", ["detach", "-force", dev]);
  }
}

/** Linux: unmounts what's mounted under `dir` and frees the loop devices
 * of images under it, with sudo -n as the releases mount them. */
function detachLoops(dir) {
  const mounts = fs
    .readFileSync("/proc/self/mounts", "utf8")
    .split("\n")
    .map((l) => l.split(" ")[1]?.replace(/\\040/g, " "))
    .filter((m) => m?.startsWith(dir))
    .sort((a, b) => b.length - a.length);
  for (const m of mounts) spawnSync("sudo", ["-n", "umount", "-l", m]);
  const loops = JSON.parse(sh("losetup", ["-J", "-l"]) || "{}").loopdevices ?? [];
  for (const l of loops)
    if (l["back-file"]?.startsWith(dir)) spawnSync("sudo", ["-n", "losetup", "-d", l.name]);
}

const json = (s) => {
  try {
    return JSON.parse(s);
  } catch {
    try {
      return JSON.parse(s.trim().split("\n").at(-1));
    } catch {
      return null;
    }
  }
};

function benchRelease(name, bin) {
  const dir = path.join(work, `r-${name}`);
  const app = path.join(dir, "app");
  const env = cloveEnv(dir);
  fs.mkdirSync(dir, { recursive: true });
  git(dir, `git clone -q ${remote} app`);
  fs.writeFileSync(path.join(app, ".env"), "SECRET=1\n");

  const run = (args) => {
    const r = spawnSync(bin, args, {
      cwd: app,
      env,
      encoding: "utf8",
      stdio: ["ignore", "pipe", "pipe"],
      timeout: 900_000,
      maxBuffer: 64 << 20,
    });
    if (r.status !== 0)
      throw new Error(`clove ${args.join(" ")}: exit ${r.status}\n${tail(r.stderr + r.stdout)}`);
    return r.stdout;
  };
  const timed = (args) => {
    const t0 = process.hrtime.bigint();
    const stdout = run(args);
    return { ms: ms(t0), stdout };
  };
  // Background work a command leaves (spare fill, deferred removal) finishes
  // before the next timed command.
  const quiet = () => {
    for (let i = 0; i < 3000; i++) {
      if (spawnSync("pgrep", ["-f", bin]).status !== 0) return;
      sleep(100);
    }
    throw new Error("clove processes still running after 300 s");
  };
  // Linux has no spare: a btrfs snapshot needs no mount to get ahead of.
  const hasSpare =
    OS === "macos" && spawnSync(bin, ["spare", "--help"], { env, stdio: "ignore" }).status === 0;
  const spare = (on) => fs.writeFileSync(env.CLOVE_CONFIG, hasSpare ? `spare = ${on}\n` : "");
  const spareReady = () => {
    for (let i = 0; i < 120; i++) {
      quiet();
      const st = String(json(run(["spare", "--json"]))?.spare ?? "");
      if (st.startsWith("Ready")) return;
      if (st.startsWith("Unsupported") || st === "Off") throw new Error(`spare: ${st}`);
      sleep(500);
    }
    throw new Error("the spare never got ready");
  };

  const res = {
    version: name,
    cli_version: spawnSync(bin, ["--version"], { env, encoding: "utf8" }).stdout?.trim() ?? null,
  };
  spare(false);
  const init = timed(["init", "--json"]);
  res.init_ms = round(init.ms);
  res.init_steps = Object.fromEntries(
    (json(init.stdout)?.timings ?? []).map((t) => [t.step, round(t.ms)]),
  );
  log(`${name}: init ${Math.round(init.ms)} ms`);

  let n = 0;
  const mode = (m, count = cycles) => {
    const r = { new_ms: [], rm_ms: [], steps: [], missed_spare: 0 };
    for (let i = 0; i < warmup + count; i++) {
      if (m === "spare") spareReady();
      quiet();
      const branch = `bench-${m}-${++n}`;
      const nw = timed(["new", branch, "--no-fetch", "--no-cd", "--json"]);
      const info = json(nw.stdout);
      quiet();
      const rm = timed(["rm", info?.name ?? branch, "--json"]);
      const steps = Object.fromEntries((info?.timings ?? []).map((t) => [t.step, round(t.ms)]));
      const warm = i < warmup;
      log(
        `${name} ${m} ${i + 1}${warm ? " (warmup)" : ""}: new ${Math.round(nw.ms)} ms, rm ${Math.round(rm.ms)} ms`,
      );
      if (warm) continue;
      r.new_ms.push(round(nw.ms));
      r.rm_ms.push(round(rm.ms));
      r.steps.push(steps);
      if (info?.failed_steps?.length)
        r.failed_steps = [...(r.failed_steps ?? []), ...info.failed_steps];
      if (m === "spare" && !("claim spare" in steps)) r.missed_spare++;
    }
    return r;
  };
  res.cold = mode("cold");
  if (hasSpare) {
    spare(true);
    res.spare = mode("spare");
    spare(false);
    quiet();
    run(["spare", "--discard", "--json"]);
  } else res.spare = null;
  if (workload === "mono") {
    // The base moves one commit past the golden image (no fetch: the
    // remote-tracking ref is set by hand), so `new` has to check it out.
    git(
      app,
      `export GIT_INDEX_FILE=$PWD/../moved.index
       git read-tree origin/main
       blob=$(echo moved | git hash-object -w --stdin)
       git update-index --add --cacheinfo 100644,$blob,moved.txt
       c=$(git commit-tree $(git write-tree) -p origin/main -m moved)
       git update-ref refs/remotes/origin/main $c`,
    );
    // Half the cycles: on this repo each one takes ~10 s, rm included.
    res.moved = mode("moved", Math.ceil(cycles / 2));
  }
  return res;
}

/* ---------------------------------------------------------------- main */

const gitPath = spawnSync("sh", ["-c", "command -v git; git --version"], {
  env: env0,
  encoding: "utf8",
}).stdout.trim();
const report = {
  bench: "clove-release",
  os: OS,
  workload,
  job,
  jobs,
  machine: machine(),
  ...(process.env.CLOVE_BENCH_VM ? { vm: process.env.CLOVE_BENCH_VM } : {}),
  ...(process.env.CLOVE_BENCH_HOST ? { host: process.env.CLOVE_BENCH_HOST } : {}),
  runner: process.env.ImageOS
    ? `${process.env.ImageOS} ${process.env.ImageVersion ?? ""}`.trim()
    : null,
  git: gitPath.replace("\n", ", "),
  params:
    workload === "small"
      ? { files: 5000, ignored: 20000, cycles, warmup }
      : { files: 36000, ignored: 100000, uv_packages: 3, cycles, warmup },
  started: new Date().toISOString(),
  releases: [],
};
const save = () => fs.writeFileSync(out, `${JSON.stringify(report, null, 2)}\n`);

const targets = [];
for (const tag of tags) {
  try {
    const d = download(tag);
    if (d.skipped) report.releases.push({ version: tag, skipped: d.skipped });
    else targets.push({ name: tag, bin: d.bin, published: d.published });
  } catch (e) {
    report.releases.push({ version: tag, skipped: `download failed: ${e.message.split("\n")[0]}` });
  }
}
for (const l of locals) targets.push({ ...l, published: null });

log(`${workload} fixture in ${work}; git: ${report.git}`);
let t0 = process.hrtime.bigint();
const remote = fixture();
log(`fixture ready in ${Math.round(ms(t0) / 1000)} s`);
const order = shuffle(targets, 0x9e3779b1 ^ (job * 2654435761));
log(`order: ${order.map((t) => t.name).join(" ")}`);
save();

for (const [i, t] of order.entries()) {
  const dir = path.join(work, `r-${t.name}`);
  t0 = process.hrtime.bigint();
  let res;
  try {
    res = benchRelease(t.name, t.bin);
  } catch (e) {
    log(`${t.name}: failed: ${e.message}`);
    res = { version: t.name, error: e.message };
  }
  eject(dir);
  fs.rmSync(dir, { recursive: true, force: true });
  report.releases.push({ ...res, published: t.published, order: i, took_s: ms(t0) / 1000 });
  save();
}
log(`done: ${out}`);
