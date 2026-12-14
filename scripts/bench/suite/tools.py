"""The contenders. Each makes a worktree for a new branch off origin/main and
gets it ready: local files copied and the repo's setup run.

Every contender except clove runs the same `setup.sh` (harness.py writes it
from the repo's steps), from its own post-create hook where it has one. clove
runs its configured steps, which skip when their watch paths are unchanged,
then the repo's `after_new` builds.
"""

import json
import os
import shutil
import subprocess
import tempfile
import time
from pathlib import Path

# Ignored directories that hold what a setup produces. gtr copies the ones
# found in the main checkout (its `gtr.copy.includeDirs`).
DEP_DIRS = {
    "node_modules", ".venv", "venv", "vendor", "target", "_build", "deps", ".gradle", "build",
    "dist", "obj", "bin", ".turbo", ".next", ".yarn", "public/build", ".dart_tool",
}


class Failed(Exception):
    pass


def run(cmd, cwd=None, env=None, log=None, check=True, shell=None):
    """Runs cmd, appending its output to `log`. Returns (rc, stdout).

    stdout goes to a file, not a pipe: build servers a command leaves behind
    (dotnet, Gradle, Kotlin) inherit it and would hold a pipe open forever."""
    shell = isinstance(cmd, str) if shell is None else shell
    with open(log or os.devnull, "a") as f, tempfile.TemporaryFile("w+") as out:
        f.write(f"\n$ {cmd}  (in {cwd})\n")
        f.flush()
        r = subprocess.run(cmd, cwd=cwd, env=env, shell=shell, text=True,
                           stdout=out, stderr=f, stdin=subprocess.DEVNULL)
        out.seek(0)
        stdout = out.read()
        f.write(stdout)
    if check and r.returncode != 0:
        raise Failed(f"exit {r.returncode}: {cmd if isinstance(cmd, str) else ' '.join(cmd)}")
    return r.returncode, stdout


def version_of(cmd, env):
    try:
        r = subprocess.run(cmd, shell=True, text=True, capture_output=True, env=env, timeout=30)
        return (r.stdout or r.stderr).strip().splitlines()[0] if (r.stdout or r.stderr).strip() else None
    except Exception:
        return None


class Tool:
    name = ""
    url = ""
    # True when the tool runs setup.sh itself (a hook); else the harness runs it after create.
    hooks_setup = False

    def __init__(self, ctx):
        self.ctx = ctx

    def unsupported(self):
        """None, or why this tool can't run on this machine."""
        return None

    def version(self):
        return None

    def config(self):
        """What it's configured with, as text for the result file."""
        return ""

    def one_time(self):
        """Set-up done once per repo. Returns {name: seconds} of what's worth reporting."""
        return {}

    def create(self, branch):
        """Makes the worktree; returns its path."""
        raise NotImplementedError

    def remove(self, branch, path):
        raise NotImplementedError

    def teardown(self):
        """Undoes one_time."""


class Baseline(Tool):
    name = "git-worktree"
    url = "https://git-scm.com/docs/git-worktree"

    def version(self):
        return version_of("git --version", self.ctx.env)

    def config(self):
        return ("git worktree add -b <branch> <path> origin/main; copy the main checkout's ignored env files;"
                " run setup.sh")

    def create(self, branch):
        c = self.ctx
        path = c.wt_root / f"base-{branch}"
        run(["git", "worktree", "add", "-q", "-b", branch, str(path), "origin/main"], cwd=c.repo, env=c.env, log=c.log)
        for f in c.local_files:
            (path / f).parent.mkdir(parents=True, exist_ok=True)
            shutil.copy2(c.repo / f, path / f)
        return path

    def remove(self, branch, path):
        c = self.ctx
        run(["git", "worktree", "remove", "--force", str(path)], cwd=c.repo, env=c.env, log=c.log, check=False)
        run(["git", "branch", "-q", "-D", branch], cwd=c.repo, env=c.env, log=c.log, check=False)


class Clove(Tool):
    name = "clove"
    url = "https://github.com/pierre-borckmans/clove"
    hooks_setup = True
    spare = False

    def unsupported(self):
        if self.spare and self.ctx.os != "macos":
            return "the spare is macOS only: on Linux a clone is a btrfs snapshot, with no mount to prepare"
        return None

    def version(self):
        return version_of("clove --version", self.ctx.env)

    def config(self):
        c = self.ctx
        return (f"clove new <branch> --no-fetch, spare {'on' if self.spare else 'off'}; config: fetch=false,"
                f" no service, no auto refresh; steps as in the result's `steps`"
                + (f"; then {' && '.join(c.spec.get('after_new', []))}" if c.spec.get("after_new") else ""))

    def write_config(self):
        self.ctx.write_clove_config(spare=self.spare)

    def one_time(self):
        c = self.ctx
        if c.clove_inited():
            return c.clove_init_record()
        self.write_config()
        t = time.monotonic()
        before = c.free()
        _, out = run("clove init -y --json", cwd=c.repo, env=c.env, log=c.log)
        s = time.monotonic() - t
        info = json.loads(out) if out.strip().startswith("{") else {}
        got = {"clove_init_s": s, "clove_init_disk_bytes": before - c.free(), "clove_init_timings": info.get("timings")}
        c.mark_clove_inited(got)
        return got

    def prepare_run(self):
        """Untimed: the spare state this mode expects."""
        c = self.ctx
        self.write_config()
        if c.os != "macos":
            return
        if self.spare:
            deadline = time.monotonic() + 900
            while time.monotonic() < deadline:
                _, out = run("clove spare --json", cwd=c.repo, env=c.env, log=c.log, check=False)
                if "Ready" in out or '"ready"' in out.lower():
                    return
                time.sleep(1)
            raise Failed("spare never became ready")
        run("clove spare --discard --json", cwd=c.repo, env=c.env, log=c.log, check=False)

    def create(self, branch):
        c = self.ctx
        _, out = run(["clove", "new", branch, "--json", "--no-fetch", "--no-cd"], cwd=c.repo, env=c.env, log=c.log)
        info = json.loads(out)
        self.last = info
        if info.get("failed_steps"):
            raise Failed(f"clove steps failed: {info['failed_steps']}")
        path = Path(info["path"])
        for cmd in c.spec.get("after_new", []):
            run(cmd, cwd=path, env=c.env, log=c.log)
        return path

    def remove(self, branch, path):
        c = self.ctx
        run(["clove", "rm", branch, "--purge", "--force", "--json"], cwd=c.repo, env=c.env, log=c.log, check=False)

    def teardown(self):
        c = self.ctx
        run("clove spare --discard --json", cwd=c.repo, env=c.env, log=c.log, check=False)
        run("clove deinit --json", cwd=c.repo, env=c.env, log=c.log, check=False)


class CloveSpare(Clove):
    name = "clove-spare"
    spare = True

    def one_time(self):
        return {}

    def teardown(self):
        pass


class Worktrunk(Tool):
    name = "worktrunk"
    url = "https://github.com/max-sixty/worktrunk"
    hooks_setup = True

    def version(self):
        return version_of("wt --version", self.ctx.env)

    def config_text(self):
        c = self.ctx
        # pre-start blocks until done (post-start runs in the background), so
        # `wt switch` returns with the worktree ready.
        return (f'worktree-path = "{c.wt_root}/wt-{{{{ branch | sanitize }}}}"\n\n'
                '[[pre-start]]\ncopy = "wt step copy-ignored"\n\n'
                f'[[pre-start]]\nsetup = "sh {c.setup_sh}"\n')

    def config(self):
        return "user config (WORKTRUNK_CONFIG_PATH):\n" + self.config_text()

    def one_time(self):
        c = self.ctx
        p = c.work / "worktrunk.toml"
        p.write_text(self.config_text())
        c.env["WORKTRUNK_CONFIG_PATH"] = str(p)
        c.env["WORKTRUNK_APPROVALS_PATH"] = str(c.work / "worktrunk-approvals.toml")
        return {}

    def create(self, branch):
        c = self.ctx
        _, out = run(["wt", "switch", "--create", branch, "--base", "origin/main", "--no-cd", "--yes",
                      "--format", "json"], cwd=c.repo, env=c.env, log=c.log)
        try:
            return Path(json.loads(out.strip().splitlines()[-1])["path"])
        except Exception:
            return c.wt_root / f"wt-{branch}"

    def remove(self, branch, path):
        c = self.ctx
        run(["wt", "remove", branch, "--foreground", "-D", "-f", "--yes", "--no-hooks"], cwd=c.repo, env=c.env,
            log=c.log, check=False)
        if path and Path(path).exists():
            run(["git", "worktree", "remove", "--force", str(path)], cwd=c.repo, env=c.env, log=c.log, check=False)


class Gtr(Tool):
    name = "gtr"
    url = "https://github.com/coderabbitai/git-worktree-runner"
    hooks_setup = True

    def version(self):
        return version_of("git gtr version || git gtr --version", self.ctx.env)

    def settings(self):
        c = self.ctx
        s = [("gtr.worktrees.dir", str(c.wt_root / "gtr"))]
        s += [("gtr.copy.include", f) for f in c.local_files]
        s += [("gtr.copy.includeDirs", d) for d in c.dep_dirs]
        s += [("gtr.hook.postCreate", f"sh {c.setup_sh}")]
        return s

    def config(self):
        return "git config --local:\n" + "\n".join(f"{k} = {v}" for k, v in self.settings())

    def one_time(self):
        c = self.ctx
        for k, _ in self.settings():
            run(["git", "config", "--local", "--unset-all", k], cwd=c.repo, env=c.env, log=c.log, check=False)
        for k, v in self.settings():
            run(["git", "config", "--local", "--add", k, v], cwd=c.repo, env=c.env, log=c.log)
        return {}

    def create(self, branch):
        c = self.ctx
        _, out = run(["git", "gtr", "new", branch, "--from", "origin/main", "--no-fetch", "--porcelain"],
                     cwd=c.repo, env=c.env, log=c.log)
        for line in out.splitlines():
            k, _, v = line.partition("\t")
            if k == "path":
                return Path(v)
            if k == "hook_status" and v not in ("ok", "success", "none", ""):
                raise Failed(f"gtr hook_status {v}")
        raise Failed(f"gtr printed no path: {out[-300:]}")

    def remove(self, branch, path):
        c = self.ctx
        run(["git", "gtr", "rm", branch, "--delete-branch", "--force", "--yes"], cwd=c.repo, env=c.env, log=c.log,
            check=False)

    def teardown(self):
        c = self.ctx
        for k, _ in self.settings():
            run(["git", "config", "--local", "--unset-all", k], cwd=c.repo, env=c.env, log=c.log, check=False)


class Wtp(Tool):
    name = "wtp"
    url = "https://github.com/satococoa/wtp"
    hooks_setup = True

    def unsupported(self):
        if shutil.which("wtp", path=self.ctx.env["PATH"]) is None:
            return "no wtp build for this OS and architecture"
        return None

    def version(self):
        return version_of("wtp --version", self.ctx.env)

    def config_text(self):
        c = self.ctx
        lines = ['version: "1.0"', "defaults:", f'  base_dir: "{c.wt_root / "wtp"}"', "hooks:", "  post_create:"]
        for f in c.local_files:
            lines += ["    - type: copy", f'      from: "{f}"', f'      to: "{f}"']
        lines += ["    - type: command", f'      command: "sh {c.setup_sh}"']
        return "\n".join(lines) + "\n"

    def config(self):
        return ".wtp.yml in the main checkout (excluded from git):\n" + self.config_text()

    def one_time(self):
        c = self.ctx
        (c.repo / ".wtp.yml").write_text(self.config_text())
        c.exclude(".wtp.yml")
        return {}

    def create(self, branch):
        c = self.ctx
        _, out = run(["wtp", "add", "-b", branch, "origin/main", "--quiet"], cwd=c.repo, env=c.env, log=c.log)
        lines = [l for l in out.splitlines() if l.strip()]
        return Path(lines[-1].strip()) if lines else c.wt_root / "wtp" / branch

    def remove(self, branch, path):
        c = self.ctx
        run(["wtp", "remove", "--force", "--with-branch", "--force-branch", branch], cwd=c.repo, env=c.env,
            log=c.log, check=False)

    def teardown(self):
        (self.ctx.repo / ".wtp.yml").unlink(missing_ok=True)


class Rift(Tool):
    name = "rift"
    url = "https://github.com/anomalyco/rift"

    def unsupported(self):
        c = self.ctx
        if shutil.which("rift", path=c.env["PATH"]) is None:
            return "no rift build for this OS and architecture"
        if c.os == "linux" and c.fs_type not in ("btrfs", "xfs"):
            return f"rift needs reflinks (btrfs or XFS) and has no plain-copy fallback; the work dir is on {c.fs_type}"
        return None

    def version(self):
        # rift has no --version; contenders.sh records the tag it installed.
        p = shutil.which("rift", path=self.ctx.env["PATH"])
        v = Path(p).with_name("rift.version") if p else None
        return f"rift {v.read_text().strip()}" if v and v.exists() else None

    def config(self):
        return ("rift init (once), then rift create <main checkout> --copy-all --into <dir>: a copy-on-write copy"
                " of the warm main checkout, ignored files included; then git switch -c <branch> and setup.sh")

    def one_time(self):
        c = self.ctx
        if (c.repo / ".rift").exists():
            return {}
        t = time.monotonic()
        run(["rift", "init"], cwd=c.repo, env=c.env, log=c.log)
        return {"rift_init_s": time.monotonic() - t}

    def create(self, branch):
        c = self.ctx
        (c.wt_root / "rift").mkdir(exist_ok=True)
        _, out = run(["rift", "create", str(c.repo), "--name", branch, "--into", str(c.wt_root / "rift"),
                      "--copy-all"], cwd=c.repo, env=c.env, log=c.log)
        path = Path([l for l in out.splitlines() if l.strip()][-1].strip())
        run(["git", "switch", "-q", "-c", branch], cwd=path, env=c.env, log=c.log)
        return path

    def remove(self, branch, path):
        c = self.ctx
        if path:
            run(["rift", "remove", str(path)], cwd=c.repo, env=c.env, log=c.log, check=False)
        run(["rift", "gc"], cwd=c.repo, env=c.env, log=c.log, check=False)


ALL = [Baseline, Clove, CloveSpare, Worktrunk, Gtr, Wtp, Rift]
NAMES = [t.name for t in ALL]
