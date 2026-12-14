"""Runs one repo on this machine: prepares the main checkout, sets up each
contender once, then times round-robin repetitions and writes the result file
after every run, so an interrupted run resumes where it stopped.
"""

import datetime
import json
import os
import platform
import shutil
import statistics
import subprocess
import sys
import time
import tomllib
from pathlib import Path

from . import tools as T
from .repos import REPOS

SCHEMA = "clove-bench/1"
LOCAL_FILES = (".env", ".envrc.local", ".dev.vars")


def log(msg):
    print(f"[bench {time.strftime('%H:%M:%S')}] {msg}", file=sys.stderr, flush=True)


def now_iso():
    return datetime.datetime.now(datetime.timezone.utc).isoformat(timespec="seconds")


def sh(cmd, cwd=None, env=None, capture=True, check=True, timeout=None):
    r = subprocess.run(cmd, shell=isinstance(cmd, str), cwd=cwd, env=env, text=True, timeout=timeout,
                       stdout=subprocess.PIPE if capture else None, stderr=subprocess.PIPE if capture else None)
    if check and r.returncode != 0:
        raise T.Failed(f"exit {r.returncode}: {cmd}\n{(r.stderr or '')[-2000:]}")
    return r.stdout if capture else ""


def toml_value(v):
    if isinstance(v, bool):
        return "true" if v else "false"
    if isinstance(v, list):
        return "[" + ", ".join(toml_value(x) for x in v) + "]"
    if isinstance(v, dict):
        return "{ " + ", ".join(f"{json.dumps(k)} = {toml_value(x)}" for k, x in v.items()) + " }"
    return json.dumps(v)


def fs_type(path):
    if sys.platform == "darwin":
        dev = sh(["df", str(path)]).splitlines()[-1].split()[0]
        for line in sh(["mount"]).splitlines():
            if line.startswith(dev + " "):
                return line.split("(")[1].split(",")[0].strip()
        return "unknown"
    return sh(["findmnt", "-no", "FSTYPE", "-T", str(path)]).strip()


def machine_info(target, label):
    m = {"id": label, "target": os.environ.get("BENCH_TARGET") or target, "os": "macos" if sys.platform == "darwin" else "linux",
         "arch": platform.machine(), "cpus": os.cpu_count(),
         "host": os.environ.get("BENCH_HOST") or None, "runner": os.environ.get("BENCH_RUNNER") or None}
    if sys.platform == "darwin":
        q = lambda k: subprocess.run(["sysctl", "-n", k], text=True, capture_output=True).stdout.strip()
        m["cpu"] = q("machdep.cpu.brand_string")
        m["model"] = q("hw.model")
        m["mem_gb"] = round(int(q("hw.memsize") or 0) / 2**30)
        m["os_version"] = "macOS " + sh(["sw_vers", "-productVersion"]).strip()
    else:
        m["cpus"] = len(os.sched_getaffinity(0))
        lscpu = subprocess.run(["lscpu"], text=True, capture_output=True).stdout
        m["cpu"] = next((l.split(":", 1)[1].strip() for l in lscpu.splitlines() if l.startswith("Model name")), None)
        if m["cpu"] in ("-", ""):
            m["cpu"] = None
        with open("/proc/meminfo") as f:
            m["mem_gb"] = round(int(f.readline().split()[1]) / 2**20)
        try:
            pretty = next(l.split("=", 1)[1].strip().strip('"') for l in open("/etc/os-release") if l.startswith("PRETTY_NAME"))
        except Exception:
            pretty = "Linux"
        m["os_version"] = f"{pretty}, kernel {platform.release()}"
    return m


def quantiles(xs):
    xs = sorted(x for x in xs if x is not None)
    if not xs:
        return None
    if len(xs) == 1:
        q1 = q3 = xs[0]
    else:
        q1, _, q3 = statistics.quantiles(xs, n=4, method="inclusive")
    return {"median": statistics.median(xs), "p25": q1, "p75": q3, "min": xs[0], "max": xs[-1], "n": len(xs)}


class Ctx:
    def __init__(self, name, args, machine):
        self.name = name
        self.spec = REPOS[name]
        self.args = args
        self.os = machine["os"]
        root = Path(args.work).resolve()
        self.work = root / name
        self.repo = self.work / name
        self.wt_root = self.work / "wt"
        self.logs = self.work / "logs"
        self.log = self.logs / "bench.log"
        self.setup_sh = self.work / "setup.sh"
        self.clove_home = root / "clove-home"
        self.cfg_dir = self.work / "clove-config"
        self.meta_path = self.work / "meta.json"
        self.local_files, self.dep_dirs, self.steps = [], [], []
        env = dict(os.environ)
        tools_bin = Path(os.environ.get("BENCH_TOOLS_DIR", Path.home() / ".local/share/clove-bench/tools")) / "bin"
        env["PATH"] = f"{tools_bin}:{env['PATH']}"
        env.update(self.spec.get("env", {}))
        env.update(CLOVE_HOME=str(self.clove_home), CLOVE_CONFIG=str(self.cfg_dir / "config.toml"),
                   CLOVE_NO_SERVICE="1", CLOVE_NO_UPDATE_CHECK="1", CLOVE_NO_AGENT_HOOKS="1",
                   COREPACK_ENABLE_DOWNLOAD_PROMPT="0", NEXT_TELEMETRY_DISABLED="1", TURBO_TELEMETRY_DISABLED="1",
                   DO_NOT_TRACK="1", GIT_TERMINAL_PROMPT="0")
        env.pop("CI", None)
        if sys.platform == "darwin":
            # Keg-only Homebrew libraries that mysqlclient (airflow) and pg (mastodon) build against.
            for keg in ("mysql-client", "libpq", "icu4c"):
                p = Path("/opt/homebrew/opt") / keg
                if p.exists():
                    env["PKG_CONFIG_PATH"] = f"{p}/lib/pkgconfig:{env.get('PKG_CONFIG_PATH', '')}".rstrip(":")
                    env["PATH"] = f"{p}/bin:{env['PATH']}"
        # Rust builds run out of memory with one job per CPU on small VMs.
        if "cargo" in self.spec["toolchains"] and (machine.get("mem_gb") or 64) < 16 and "CARGO_BUILD_JOBS" not in env:
            env["CARGO_BUILD_JOBS"] = str(max(2, (machine.get("mem_gb") or 8) // 2))
        self.env = env
        # Go keys its build cache on the package's directory unless -trimpath,
        # so every new worktree compiles the repo's own packages again and adds
        # them to GOCACHE. Each run's additions are deleted after it (untimed),
        # so every run starts from the same cache and the disk doesn't fill.
        self.trim = []
        if shutil.which("go", path=env["PATH"]):
            r = subprocess.run(["go", "env", "GOCACHE"], env=env, text=True, capture_output=True)
            if r.returncode == 0 and r.stdout.strip():
                self.trim.append(r.stdout.strip())

    # --- disk -------------------------------------------------------------
    def free(self):
        os.sync()
        st = os.statvfs(self.work)
        return st.f_bavail * st.f_frsize

    def settle(self, limit=30):
        """Waits until free space stops moving: deletes (btrfs cleaner, APFS) finish late."""
        last = self.free()
        deadline = time.monotonic() + limit
        while time.monotonic() < deadline:
            time.sleep(1)
            cur = self.free()
            if abs(cur - last) < 4 * 2**20:
                return cur
            last = cur
        return last

    def du(self, path):
        r = subprocess.run(["du", "-sk", str(path)], text=True, capture_output=True)
        try:
            return int(r.stdout.split()[0]) * 1024
        except (IndexError, ValueError):
            return None

    # --- git / config -----------------------------------------------------
    def exclude(self, pattern):
        ex = Path(sh(["git", "rev-parse", "--git-path", "info/exclude"], cwd=self.repo).strip())
        ex = ex if ex.is_absolute() else self.repo / ex
        ex.parent.mkdir(parents=True, exist_ok=True)
        lines = ex.read_text().splitlines() if ex.exists() else []
        if pattern not in lines:
            ex.write_text("\n".join(lines + [pattern]) + "\n")

    def write_clove_config(self, spare=False, with_steps=True):
        (self.cfg_dir / "repos").mkdir(parents=True, exist_ok=True)
        (self.cfg_dir / "config.toml").write_text(
            f'fetch = false\nspare = {"true" if spare else "false"}\n'
            '[refresh]\nauto = false\n[trash]\nkeep = "0"\n[agents]\nauto_update = false\n')
        p = self.cfg_dir / "repos" / f"{self.name}.toml"
        if with_steps:
            p.write_text("".join("[[step]]\n" + "".join(f"{k} = {toml_value(v)}\n" for k, v in st.items())
                                 for st in self.steps))
        else:
            p.unlink(missing_ok=True)

    def clove_inited(self):
        return (self.work / ".clove-inited").exists()

    def mark_clove_inited(self, record):
        # Kept with the work dir, so a result file started over keeps the init cost.
        (self.work / ".clove-inited").write_text(json.dumps(record))

    def clove_init_record(self):
        try:
            return json.loads((self.work / ".clove-inited").read_text() or "{}")
        except (OSError, ValueError):
            return {}

    # --- preparation ------------------------------------------------------
    def plan_steps(self, detected):
        spec = self.spec
        steps = []
        for st in detected:
            if st["name"] in spec.get("drop", {}):
                continue
            steps.append({**st, **spec.get("override", {}).get(st["name"], {})})
        return steps + spec.get("add", [])

    def write_setup_sh(self):
        q = lambda s: "'" + s.replace("'", "'\\''") + "'"
        out = ["#!/bin/sh", "# Generated by scripts/bench: the repo's setup, the same for every contender.",
               'log="${BENCH_STEP_LOG:-/dev/null}"', 'root=$(git rev-parse --show-toplevel)',
               "now() { perl -MTime::HiRes=time -e 'printf \"%.3f\", time'; }",
               'echo "start $(now) $root" >>"$log"']
        for st in self.steps:
            cmd = st.get("warm") or st.get("setup")
            if not cmd:
                continue
            out += ["t0=$(now)",
                    f'( cd "$root" && {cmd} ) || {{ echo "fail {st["name"]}" >>"$log"; exit 1; }}',
                    f'echo "step {st["name"]} $t0 $(now)" >>"$log"']
        out += ['echo "ok $(now)" >>"$log"']
        self.setup_sh.write_text("\n".join(out) + "\n")
        _ = q

    def find_local_files(self):
        out = sh(["git", "ls-files", "-o", "-i", "--exclude-standard"], cwd=self.repo).splitlines()
        # Not the .env files packages ship inside node_modules and the like.
        return [f for f in out if f and (Path(f).name in LOCAL_FILES or Path(f).name.startswith(".env."))
                and not any(part in T.DEP_DIRS for part in Path(f).parts[:-1])]

    def find_dep_dirs(self):
        out = sh(["git", "ls-files", "-o", "-i", "--exclude-standard", "--directory"], cwd=self.repo).splitlines()
        dirs = [d.rstrip("/") for d in out if d.endswith("/")]
        return [d for d in dirs if Path(d).name in T.DEP_DIRS or d in T.DEP_DIRS]

    def prepare(self, result):
        if (self.work / ".prepared").exists() and self.meta_path.exists():
            meta = json.loads(self.meta_path.read_text())
            self.steps, self.local_files, self.dep_dirs = meta["steps"], meta["local_files"], meta["dep_dirs"]
            log(f"{self.name}: reusing the prepared main checkout")
            return
        self.cleanup()
        self.work.mkdir(parents=True)
        self.logs.mkdir()
        self.wt_root.mkdir()
        spec = self.spec
        sh(["git", "init", "-q", "-b", "main", str(self.repo)])
        sh(["git", "remote", "add", "origin", spec["url"]], cwd=self.repo)
        t = time.monotonic()
        sh(["git", "fetch", "-q", "--depth", "1", "origin", spec["commit"]], cwd=self.repo, timeout=3600)
        fetch_s = time.monotonic() - t
        sh("git checkout -q FETCH_HEAD -B main && git update-ref refs/remotes/origin/main HEAD"
           " && git symbolic-ref refs/remotes/origin/HEAD refs/remotes/origin/main", cwd=self.repo)
        if "prepare" in spec:
            sh(spec["prepare"], cwd=self.repo, env=self.env)
        self.write_clove_config(with_steps=False)
        detected = tomllib.loads(sh(["clove", "config"], cwd=self.repo, env=self.env)).get("step", [])
        self.steps = self.plan_steps(detected)
        self.write_setup_sh()
        log(f"{self.name}: detected {[s['name'] for s in detected]}")
        log(f"{self.name}: setup steps {[s['name'] for s in self.steps]}")
        # The main checkout gets the full setup: it warms the package caches for
        # everyone and is what worktrunk, gtr and rift copy from.
        t = time.monotonic()
        step_log = self.logs / "steps-main.txt"
        with open(self.log, "a") as f:
            r = subprocess.run(["sh", str(self.setup_sh)], cwd=self.repo, env={**self.env, "BENCH_STEP_LOG": str(step_log)},
                               stdout=f, stderr=subprocess.STDOUT, stdin=subprocess.DEVNULL)
        main_setup_s = time.monotonic() - t
        if r.returncode != 0:
            tail = step_log.read_text()[-500:] if step_log.exists() else ""
            raise T.Failed(f"setup failed in the main checkout ({tail.strip()}); see {self.log}")
        check = spec.get("check")
        if check:
            r = subprocess.run(check, shell=True, cwd=self.repo, env=self.env, capture_output=True, text=True)
            if r.returncode != 0:
                raise T.Failed(f"the check fails in the main checkout: {check}: {(r.stdout + r.stderr)[-500:]}")
        dirty = [l for l in sh(["git", "status", "--porcelain", "--untracked-files=no"], cwd=self.repo).splitlines() if l]
        self.local_files = self.find_local_files()
        self.dep_dirs = self.find_dep_dirs()
        meta = {"detected": detected, "steps": self.steps, "local_files": self.local_files, "dep_dirs": self.dep_dirs,
                "fetch_s": fetch_s, "main_setup_s": main_setup_s, "main_setup_steps": parse_steps(step_log),
                "tracked_files": int(sh("git ls-files | wc -l", cwd=self.repo).strip()),
                "main_dirty_after_setup": dirty}
        self.meta_path.write_text(json.dumps(meta, indent=2))
        (self.work / ".prepared").touch()
        log(f"{self.name}: main checkout ready in {main_setup_s:.0f}s; local files {self.local_files};"
            f" {len(self.dep_dirs)} dependency dirs")

    def cleanup(self):
        if not self.work.exists():
            return
        if self.repo.exists():
            for c in (T.Clove(self),):
                try:
                    c.teardown()
                except Exception as e:
                    log(f"teardown {c.name}: {e}")
            subprocess.run(["git", "worktree", "prune"], cwd=self.repo, capture_output=True)
        clones = self.work / f"{self.name}.clove"
        for p in (self.wt_root, clones):
            if p.exists():
                subprocess.run(["chmod", "-R", "u+w", str(p)], capture_output=True)
        if sys.platform != "darwin":
            # rift turns the main checkout and its copies into btrfs subvolumes.
            subprocess.run(f"sudo -n btrfs subvolume list -o {self.work} 2>/dev/null | awk '{{print $NF}}'",
                           shell=True, capture_output=True)
            for d in [self.repo, *self.wt_root.glob("rift/*")] if self.wt_root.exists() else [self.repo]:
                subprocess.run(["sudo", "-n", "btrfs", "subvolume", "delete", str(d)], capture_output=True)
        shutil.rmtree(self.work, ignore_errors=True)
        if self.work.exists():
            subprocess.run(["sudo", "-n", "rm", "-rf", str(self.work)], capture_output=True)


def parse_steps(path):
    out = {}
    if not Path(path).exists():
        return out
    for line in Path(path).read_text().splitlines():
        p = line.split()
        if len(p) == 4 and p[0] == "step":
            out[p[1]] = float(p[3]) - float(p[2])
    return out


def setup_finished(path):
    if not Path(path).exists():
        return False, "setup.sh never ran"
    lines = Path(path).read_text().splitlines()
    if lines and lines[-1].startswith("ok"):
        return True, None
    fail = next((l for l in lines if l.startswith("fail")), None)
    return False, (fail or "setup.sh stopped early")


def save(path, result):
    tmp = path.with_suffix(".tmp")
    tmp.write_text(json.dumps(result, indent=2) + "\n")
    tmp.replace(path)


def summarize(result):
    out = {}
    for tool in result["tools"]:
        runs = [r for r in result["runs"] if r["tool"] == tool and not r["warmup"]]
        ok = [r for r in runs if r["ok"]]
        out[tool] = {"runs": len(runs), "failed": len(runs) - len(ok),
                     "ready_s": quantiles([r["ready_s"] for r in ok]),
                     "disk_bytes": quantiles([r["disk_bytes"] for r in ok]),
                     "du_bytes": quantiles([r["du_bytes"] for r in ok]),
                     "status_s": quantiles([r["status_s"] for r in ok])}
    return out


def run_repo(name, args, machine):
    ctx = Ctx(name, args, machine)
    out_dir = Path(args.out) / machine["id"]
    out_dir.mkdir(parents=True, exist_ok=True)
    path = out_dir / f"{name}.json"
    result = json.loads(path.read_text()) if path.exists() else None
    if result and result.get("complete") and not args.force:
        log(f"{name}: complete in {path}, skipping (--force reruns)")
        return result
    if result and not args.resume:
        log(f"{name}: {path} exists and is not complete; starting over (--resume keeps its runs)")
        result = None
    spec = ctx.spec
    runs = args.runs or spec.get("runs") or (result or {}).get("plan", {}).get("runs") or 7
    warmup = spec.get("warmup", 1) if args.warmup is None else args.warmup
    if result is None:
        result = {"schema": SCHEMA, "repo": name, "url": spec["url"], "commit": spec["commit"], "why": spec["why"],
                  "toolchains": spec["toolchains"], "machine": machine, "started_at": now_iso(), "complete": False,
                  "plan": {"runs": runs, "warmup": warmup, "order": "round-robin, rotated by one each repetition"},
                  "tools": {}, "one_time": {}, "runs": []}
    result["plan"].update(runs=runs, warmup=warmup)

    ctx.prepare(result)
    meta = json.loads(ctx.meta_path.read_text())
    result["setup"] = {
        "detected": [s["name"] for s in meta["detected"]], "dropped": spec.get("drop", {}),
        "added": [s["name"] for s in spec.get("add", [])], "steps": meta["steps"], "env": spec.get("env", {}),
        "after_new": spec.get("after_new", []), "local_files": meta["local_files"], "dep_dirs": meta["dep_dirs"],
        "check": spec.get("check"), "setup_sh": ctx.setup_sh.read_text()}
    result["tracked_files"] = meta["tracked_files"]
    result["fs"] = ctx_fs = fs_type(ctx.work)
    ctx.fs_type = ctx_fs
    result["one_time"].setdefault("fetch_s", meta["fetch_s"])
    result["one_time"].setdefault("main_setup_s", meta["main_setup_s"])
    result["one_time"].setdefault("main_setup_steps", meta["main_setup_steps"])
    result["main_dirty_after_setup"] = meta["main_dirty_after_setup"]
    result["clove_commit"] = args.clove_commit

    tools = []
    for cls in T.ALL:
        if cls.name not in args.tools:
            continue
        t = cls(ctx)
        why = t.unsupported()
        info = {"url": t.url, "version": t.version(), "config": t.config(), "supported": why is None,
                "reason": why}
        result["tools"][t.name] = info
        if why:
            log(f"{name}: {t.name} unsupported here: {why}")
            continue
        tools.append(t)
    for t in tools:
        try:
            got = t.one_time()
        except T.Failed as e:
            result["tools"][t.name].update(supported=False, reason=f"one-time setup failed: {e}")
            log(f"{name}: {t.name} one-time setup failed: {e}")
            continue
        for k, v in got.items():
            result["one_time"].setdefault(k, v)
    tools = [t for t in tools if result["tools"][t.name]["supported"]]
    save(path, result)

    done = {(r["rep"], r["tool"]) for r in result["runs"]}
    rep = 0
    while rep < warmup + runs:
        k = rep % len(tools) if tools else 0
        for i, t in enumerate(tools[k:] + tools[:k]):
            if (rep, t.name) in done:
                continue
            row = measure(ctx, t, rep, i, rep < warmup)
            result["runs"].append(row)
            result["summary"] = summarize(result)
            save(path, result)
            log(f"{name} rep {rep}{' (warm-up)' if rep < warmup else ''} {t.name}: "
                f"{'ok' if row['ok'] else 'FAILED ' + str(row['error'])[:200]} ready {row['ready_s'] or 0:.2f}s"
                f" disk {(row['disk_bytes'] or 0) / 2**20:.0f} MB")
        # Long repos get 5 timed runs instead of 7: when one repetition of
        # every contender takes over 8 minutes, 7 runs cost an hour more for
        # little change in the median.
        if rep == 0 and not (args.runs or spec.get("runs")) and runs == 7:
            took = sum((r["ready_s"] or 0) + (r.get("rm_s") or 0) for r in result["runs"] if r["rep"] == 0)
            if took > 480:
                runs = 5
                result["plan"].update(runs=5, runs_reason=f"one repetition took {took / 60:.0f} min (over 8)")
                save(path, result)
                log(f"{name}: one repetition took {took / 60:.0f} min; 5 timed runs")
        rep += 1

    if spec.get("diagnose_cargo") and "clove" in [t.name for t in tools] and "cargo_diagnosis" not in result:
        result["cargo_diagnosis"] = diagnose_cargo(ctx)
    result["summary"] = summarize(result)
    result["complete"] = True
    result["finished_at"] = now_iso()
    save(path, result)
    log(f"{name}: wrote {path}")
    if not args.keep:
        for t in tools:
            try:
                t.teardown()
            except Exception as e:
                log(f"teardown {t.name}: {e}")
        ctx.cleanup()
        log(f"{name}: cleaned up {ctx.work}")
    return result


def measure(ctx, tool, rep, order_index, warmup):
    branch = f"bench-{rep}-{tool.name}"
    step_log = ctx.logs / f"steps-{branch}.txt"
    step_log.unlink(missing_ok=True)
    ctx.env["BENCH_STEP_LOG"] = str(step_log)
    row = {"rep": rep, "tool": tool.name, "order": order_index, "warmup": warmup, "started_at": now_iso(),
           "ok": False, "error": None, "ready_s": None, "create_s": None, "setup_s": None, "disk_bytes": None,
           "du_bytes": None, "status_s": None, "check_ok": None, "check_s": None, "rm_s": None, "steps": {}}
    with open(ctx.log, "a") as f:
        f.write(f"\n===== rep {rep} {tool.name} {branch} =====\n")
    path = None
    clear_stale(ctx, tool, branch)
    cache_before = {d: cache_files(d) for d in ctx.trim}
    try:
        if hasattr(tool, "prepare_run"):
            tool.prepare_run()
        before = ctx.settle()
        t0 = time.monotonic()
        try:
            path = tool.create(branch)
            row["create_s"] = time.monotonic() - t0
            if not tool.hooks_setup:
                t1 = time.monotonic()
                T.run(["sh", str(ctx.setup_sh)], cwd=path, env=ctx.env, log=ctx.log)
                row["setup_s"] = time.monotonic() - t1
            row["ready_s"] = time.monotonic() - t0
        finally:
            row["disk_bytes"] = before - ctx.free()
        if tool.name.startswith("clove"):
            info = getattr(tool, "last", {}) or {}
            row["clove"] = {"total_ms": info.get("total_ms"), "timings": info.get("timings"),
                            "skipped_steps": info.get("skipped_steps")}
        else:
            ok, why = setup_finished(step_log)
            row["steps"] = parse_steps(step_log)
            if not ok:
                raise T.Failed(f"not ready: {why}")
        if not path or not Path(path).is_dir():
            raise T.Failed(f"no worktree at {path}")
        row["path"] = str(path)
        t = time.monotonic()
        sh(["git", "status", "--porcelain"], cwd=path, env=ctx.env)
        row["status_s"] = time.monotonic() - t
        row["du_bytes"] = ctx.du(path)
        check = ctx.spec.get("check")
        if check:
            t = time.monotonic()
            r = subprocess.run(check, shell=True, cwd=path, env=ctx.env, capture_output=True, text=True, timeout=900,
                               stdin=subprocess.DEVNULL)
            row["check_s"] = time.monotonic() - t
            row["check_ok"] = r.returncode == 0
            if not row["check_ok"]:
                raise T.Failed(f"check failed: {check}: {(r.stdout + r.stderr)[-400:]}")
        row["ok"] = True
    except (T.Failed, subprocess.SubprocessError, OSError, ValueError, KeyError) as e:
        row["error"] = str(e)[-1500:]
    finally:
        t = time.monotonic()
        try:
            tool.remove(branch, path)
        except Exception as e:
            row["error"] = (row["error"] or "") + f" | remove: {e}"
        row["rm_s"] = time.monotonic() - t
        if path and Path(path).exists() and not tool.name.startswith("clove"):
            subprocess.run(["chmod", "-R", "u+w", str(path)], capture_output=True)
            shutil.rmtree(path, ignore_errors=True)
        subprocess.run(["git", "worktree", "prune"], cwd=ctx.repo, capture_output=True)
        for d, before_files in cache_before.items():
            for f in cache_files(d) - before_files:
                Path(f).unlink(missing_ok=True)
        ctx.settle()
    return row


def cache_files(d):
    out = set()
    for root, _, files in os.walk(d):
        out.update(os.path.join(root, f) for f in files)
    return out


def clear_stale(ctx, tool, branch):
    """Removes what an interrupted run left under this run's branch name."""
    try:
        tool.remove(branch, None)
    except Exception:
        pass
    wts = sh(["git", "worktree", "list", "--porcelain"], cwd=ctx.repo, check=False)
    cur = None
    for line in wts.splitlines():
        if line.startswith("worktree "):
            cur = line.split(" ", 1)[1]
        elif line == f"branch refs/heads/{branch}" and cur:
            subprocess.run(["git", "worktree", "remove", "--force", cur], cwd=ctx.repo, capture_output=True)
    subprocess.run(["git", "worktree", "prune"], cwd=ctx.repo, capture_output=True)
    subprocess.run(["git", "branch", "-q", "-D", branch], cwd=ctx.repo, capture_output=True)
    for p in (ctx.wt_root / "rift" / branch, ctx.wt_root / f"base-{branch}", ctx.wt_root / f"wt-{branch}",
              ctx.wt_root / "gtr" / branch, ctx.wt_root / "wtp" / branch):
        if p.exists():
            if p.parent.name == "rift":
                subprocess.run(["rift", "remove", str(p)], cwd=ctx.repo, env=ctx.env, capture_output=True)
            subprocess.run(["chmod", "-R", "u+w", str(p)], capture_output=True)
            shutil.rmtree(p, ignore_errors=True)


def diagnose_cargo(ctx):
    """Why cargo rebuilds in a clone: the first dirty reasons cargo logs."""
    try:
        _, out = T.run(["clove", "new", "diag", "--json", "--no-fetch", "--no-cd"], cwd=ctx.repo, env=ctx.env, log=ctx.log)
        clone = json.loads(out)["path"]
        log_path = ctx.logs / "cargo-diagnosis.log"
        with open(log_path, "w") as f:
            subprocess.run("cargo build -v", shell=True, cwd=clone, stdout=f, stderr=subprocess.STDOUT,
                           env={**ctx.env, "CARGO_LOG": "cargo::core::compiler::fingerprint=info", "NO_COLOR": "1",
                                "CARGO_TERM_COLOR": "never"})
        lines = log_path.read_text(errors="replace").splitlines()
        reasons = [l[:400] for l in lines if any(k in l.lower() for k in ("dirty", "stale", "fingerprint"))][:60]
        compiled = [l.strip().split()[1] for l in lines if l.strip().startswith("Compiling")]
        return {"crates_compiled": len(compiled), "first_compiled": compiled[:40], "first_dirty_reasons": reasons}
    except Exception as e:
        return {"error": str(e)}
    finally:
        T.run(["clove", "rm", "diag", "--purge", "--force", "--json"], cwd=ctx.repo, env=ctx.env, log=ctx.log,
              check=False)
