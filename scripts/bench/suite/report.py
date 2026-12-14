"""Reads result files: prints tables, and builds the site's data file."""

import datetime
import json
import subprocess
from pathlib import Path

from .repos import REPOS
from . import tools as T

SITE_SCHEMA = "clove-bench-site/1"
TOOL_LABELS = {
    "git-worktree": "git worktree add + setup",
    "clove": "clove new",
    "clove-spare": "clove new (spare)",
    "worktrunk": "worktrunk",
    "gtr": "git-worktree-runner",
    "wtp": "wtp",
    "rift": "rift",
}


def load(paths):
    files = []
    for p in map(Path, paths):
        files += sorted(p.rglob("*.json")) if p.is_dir() else [p]
    out = []
    for f in files:
        try:
            r = json.loads(f.read_text())
        except (OSError, ValueError):
            continue
        if r.get("schema", "").startswith("clove-bench/"):
            r["_file"] = str(f)
            out.append(r)
    return out


def human_s(s):
    if s is None:
        return "-"
    if s < 1:
        return f"{s * 1000:.0f} ms"
    if s < 120:
        return f"{s:.1f} s"
    return f"{s / 60:.1f} min"


def human_b(b):
    if b is None:
        return "-"
    neg = b < 0
    b = abs(b)
    for unit, n in (("GB", 2**30), ("MB", 2**20), ("KB", 2**10)):
        if b >= n:
            v = f"{b / n:.1f}" if b < 10 * n else f"{b / n:.0f}"
            return f"{'-' if neg else ''}{v} {unit}"
    return f"{'-' if neg else ''}{b} B"


def table(paths):
    results = load(paths)
    by_machine = {}
    for r in results:
        by_machine.setdefault(r["machine"]["id"], []).append(r)
    for mid, rows in sorted(by_machine.items()):
        tools = [t for t in T.NAMES if any(t in r["tools"] for r in rows)]
        m = rows[0]["machine"]
        print(f"\n### {mid}: {m.get('host') or m.get('runner') or ''} {m.get('cpus')} CPUs, {m.get('mem_gb')} GB,"
              f" {m.get('os_version')}\n")
        print("Median time to ready (disk per worktree):\n")
        print("| repo | " + " | ".join(tools) + " |")
        print("|---" * (len(tools) + 1) + "|")
        for r in sorted(rows, key=lambda r: list(REPOS).index(r["repo"]) if r["repo"] in REPOS else 99):
            cells = []
            for t in tools:
                info = r["tools"].get(t)
                s = (r.get("summary") or {}).get(t)
                if not info:
                    cells.append("")
                elif not info["supported"]:
                    cells.append("n/a")
                elif not s or not s["ready_s"]:
                    cells.append("failed" if s and s["failed"] else "...")
                else:
                    f = f" ({s['failed']} failed)" if s["failed"] else ""
                    cells.append(f"{human_s(s['ready_s']['median'])} ({human_b(s['disk_bytes']['median'])}){f}")
            done = "" if r.get("complete") else " (partial)"
            print(f"| {r['repo']}{done} | " + " | ".join(cells) + " |")


def short_s(s):
    if s is None:
        return "-"
    if s < 1:
        return f"{s * 1000:.0f}ms"
    if s < 100:
        return f"{s:.1f}s" if s < 10 else f"{s:.0f}s"
    return f"{s / 60:.1f}m"


def short_b(b):
    if b is None:
        return "-"
    b = max(b, 0)
    for unit, n in (("G", 2**30), ("M", 2**20), ("K", 2**10)):
        if b >= n:
            return f"{b / n:.1f}{unit}" if b < 10 * n else f"{b / n:.0f}{unit}"
    return "0"


def doc(paths, os_name, metric):
    """One narrow table per OS for docs/benchmarks.md: the median of `metric`
    (ready_s or disk_bytes) per repo and contender, all machines of that OS."""
    rows = [r for r in load(paths) if r["machine"]["os"] == os_name]
    tools = [t for t in T.NAMES if any((r["tools"].get(t) or {}).get("supported") for r in rows)]
    fmt = short_s if metric == "ready_s" else short_b
    heads = {"git-worktree": "worktree", "clove-spare": "spare"}
    several = len({r["machine"]["id"] for r in rows}) > 1
    print("| repo | " + ("vm | " if several else "") + " | ".join(heads.get(t, t) for t in tools) + " |")
    print("|---" * (len(tools) + 1 + several) + "|")
    for r in sorted(rows, key=lambda r: list(REPOS).index(r["repo"]) if r["repo"] in REPOS else 99):
        cells = []
        for t in tools:
            info = r["tools"].get(t)
            st = (r.get("summary") or {}).get(t) or {}
            if not info or not info["supported"]:
                cells.append("n/a")
            elif not st.get(metric):
                cells.append("fail")
            else:
                cells.append(fmt(st[metric]["median"]) + ("*" if st.get("failed") else ""))
        where = f"{r['machine'].get('target')} | " if several else ""
        partial = "" if r.get("complete") else " (partial)"
        print(f"| {r['repo']}{partial} | {where}" + " | ".join(cells) + " |")


def site(paths, out):
    results = load(paths)
    out = Path(out)
    tools, machines, repos, rows, one_time = {}, {}, {}, [], []
    for r in results:
        m = r["machine"]
        machines[m["id"]] = {k: m.get(k) for k in ("id", "os", "target", "arch", "host", "model", "runner", "cpu",
                                                   "cpus", "mem_gb", "os_version")} | {"fs": r.get("fs")}
        setup = r.get("setup", {})
        repos[r["repo"]] = {
            "id": r["repo"], "url": r["url"], "commit": r["commit"], "why": REPOS.get(r["repo"], {}).get("why", r["why"]), "toolchains": r["toolchains"],
            "tracked_files": r.get("tracked_files"), "steps": [s["name"] for s in setup.get("steps", [])],
            "detected": setup.get("detected"), "dropped": setup.get("dropped"), "added": setup.get("added"),
            "after_new": setup.get("after_new"), "check": setup.get("check")}
        for name, info in r["tools"].items():
            t = tools.setdefault(name, {"id": name, "label": TOOL_LABELS.get(name, name), "url": info["url"],
                                        "versions": {}, "config": info["config"]})
            if info.get("version"):
                t["versions"][m["id"]] = info["version"]
            s = (r.get("summary") or {}).get(name) or {}
            runs = [x for x in r["runs"] if x["tool"] == name and not x["warmup"]]
            rows.append({
                "repo": r["repo"], "machine": m["id"], "os": m["os"], "tool": name,
                "supported": info["supported"], "reason": info.get("reason"),
                "complete": r.get("complete", False),
                "runs": s.get("runs", 0), "failed": s.get("failed", 0),
                "ready_s": s.get("ready_s"), "disk_bytes": s.get("disk_bytes"), "du_bytes": s.get("du_bytes"),
                "status_s": s.get("status_s"),
                "raw": [{"ready_s": x["ready_s"], "disk_bytes": x["disk_bytes"], "ok": x["ok"],
                         "error": (x["error"] or "")[:300] or None} for x in runs],
            })
        ot = r.get("one_time", {})
        one_time.append({"repo": r["repo"], "machine": m["id"], **{k: ot.get(k) for k in (
            "clove_init_s", "clove_init_disk_bytes", "rift_init_s", "main_setup_s", "fetch_s")},
            "clove_version": (r["tools"].get("clove") or {}).get("version"), "clove_commit": r.get("clove_commit"),
            "plan": r.get("plan"), "started_at": r.get("started_at"), "finished_at": r.get("finished_at")})
    order = {n: i for i, n in enumerate(REPOS)}
    data = {
        "schema": SITE_SCHEMA,
        "generated_at": datetime.datetime.now(datetime.timezone.utc).isoformat(timespec="seconds"),
        "tools": [tools[n] for n in T.NAMES if n in tools],
        "machines": sorted(machines.values(), key=lambda m: m["id"]),
        "repos": sorted(repos.values(), key=lambda r: order.get(r["id"], 99)),
        "results": sorted(rows, key=lambda x: (x["machine"], order.get(x["repo"], 99), T.NAMES.index(x["tool"]))),
        "one_time": sorted(one_time, key=lambda x: (x["machine"], order.get(x["repo"], 99))),
    }
    out.parent.mkdir(parents=True, exist_ok=True)
    out.write_text(json.dumps(data, indent=2) + "\n")
    # The site lints its data files with biome; format the same way when it's installed.
    site_dir = next((p for p in out.parents if (p / "biome.json").exists()), None)
    if site_dir and (site_dir / "node_modules" / ".bin" / "biome").exists():
        subprocess.run([str(site_dir / "node_modules" / ".bin" / "biome"), "format", "--write", str(out)],
                       cwd=site_dir, capture_output=True)
    print(f"wrote {out}: {len(results)} result files, {len(rows)} rows")
