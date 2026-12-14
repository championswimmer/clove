// Managed by clove (`clove agents install`; `clove agents remove` removes this file).
import { Plugin, Worktree } from "@opencode/plugin";
import { spawn } from "node:child_process";
import { randomUUID } from "node:crypto";

const MANAGED_HINT = "This repository is managed by clove. Use `clove new <branch> --json` instead of `git worktree add`, and run `clove guide` for commands.";

function abortReason(signal) {
  return signal.reason ?? new Error("clove canceled");
}

function runClove(args, { cwd, stdin, signal, timeoutMs } = {}) {
  return new Promise((resolve, reject) => {
    if (signal?.aborted) {
      reject(abortReason(signal));
      return;
    }
    const detached = process.platform !== "win32";
    const child = spawn("clove", args, { cwd, detached, stdio: ["pipe", "pipe", "pipe"] });
    let stdout = "";
    let stderr = "";
    let timer, killTimer, stopReason, spawnError;
    const killGroup = (sig) => {
      if (detached && child.pid) {
        try {
          process.kill(-child.pid, sig);
          return;
        } catch {
          // The group may already be gone.
        }
      }
      child.kill(sig);
    };
    const stop = (error) => {
      if (stopReason !== undefined) return;
      stopReason = error;
      killGroup("SIGTERM");
      killTimer = setTimeout(() => killGroup("SIGKILL"), 2000);
      killTimer.unref();
    };
    const onAbort = () => stop(abortReason(signal));
    child.stdout.setEncoding("utf8").on("data", (chunk) => { stdout += chunk; });
    child.stderr.setEncoding("utf8").on("data", (chunk) => { stderr += chunk; });
    // A child that exits before consuming JSON can close its stdin early.
    child.stdin.on("error", () => {});
    child.on("error", (error) => { spawnError ??= error; });
    child.once("close", (code, killedBy) => {
      clearTimeout(timer);
      clearTimeout(killTimer);
      signal?.removeEventListener("abort", onAbort);
      if (stopReason !== undefined) {
        // The leader was reaped, but descendants with no inherited pipes
        // may still be alive. Don't let those race the cancellation cleanup.
        if (detached) killGroup("SIGKILL");
        reject(stopReason);
      } else if (spawnError) reject(spawnError);
      else if (code === 0) resolve(stdout);
      else reject(Object.assign(new Error(stderr.trim() || `clove exited (${code ?? killedBy})`), { code, stderr, stdout }));
    });
    signal?.addEventListener("abort", onAbort, { once: true });
    if (timeoutMs != null) timer = setTimeout(() => stop(new Error("clove timed out")), timeoutMs);
    child.stdin.end(stdin);
  });
}

// With --json, clove reports failures on stdout as {"error": "..."}.
async function cloveJson(args, cwd, signal) {
  let stdout;
  try {
    stdout = await runClove(args, { cwd, signal });
  } catch (error) {
    let reported;
    try {
      reported = JSON.parse(error?.stdout ?? "")?.error;
    } catch {}
    throw reported ? new Error(reported) : error;
  }
  return JSON.parse(stdout);
}

const TOOLS = [
  {
    name: "clove_new",
    description: "Create a clove clone: a git worktree with dependencies installed, ready in about a second. Use it instead of `git worktree add`. Returns the clone's path, name and branch.",
    input: {
      type: "object",
      properties: {
        branch: { type: "string", description: "Branch to check out, created from base if it does not exist. `pr:123` checks out pull request 123. Omit for a generated name." },
        base: { type: "string", description: "Start point for a new branch." },
      },
      additionalProperties: false,
    },
    args: ({ branch, base }) => ["new", "--json", ...(base ? ["--base", base] : []), ...(branch ? ["--", branch] : [])],
    result: ({ path, name, branch }) => ({ path, name, branch }),
  },
  {
    name: "clove_list",
    description: "List this repo's clove clones: name, branch, path and git state.",
    input: { type: "object", properties: {}, additionalProperties: false },
    args: () => ["ls", "--json"],
    result: (clones) => clones.map(({ name, branch, path, dirty, ahead, behind }) => ({ name, branch, path, dirty, ahead, behind })),
  },
  {
    name: "clove_remove",
    description: "Remove a clove clone by name, with its branch unless that holds unpushed work. Remove only clones you made. Refuses a clone with uncommitted changes.",
    input: {
      type: "object",
      properties: {
        name: { type: "string", description: "Clone name, as clove_list shows it." },
        force: { type: "boolean", description: "Remove even with uncommitted changes; they go to the trash with the clone (`clove restore` brings them back). Only when the user explicitly asked for that." },
      },
      required: ["name"],
      additionalProperties: false,
    },
    args: ({ name, force }) => ["rm", "--json", ...(force ? ["--force"] : []), "--", name],
  },
];

async function isManaged(cwd) {
  try {
    const stdout = await runClove(["hook", "check"], { cwd, timeoutMs: 3000 });
    return JSON.parse(stdout)?.managed === true;
  } catch {
    return false;
  }
}

export default Plugin.define({
  id: "clove",
  async setup(ctx) {
    const projectDir = ctx.location.project.canonical ?? ctx.location.directory;
    // Unmanaged repositories keep OpenCode's default Git strategy.
    if (!await isManaged(projectDir)) return;
    await ctx.worktree.transform((editor) => {
      editor.add({
        id: "clove",
        async create({ sourceDirectory, directory, branch }, { signal }) {
          const requestId = randomUUID();
          try {
            const stdout = await runClove(["hook", "opencode-worktree-create"], {
              cwd: sourceDirectory,
              stdin: JSON.stringify({ sourceDirectory, directory, branch, requestId }),
              signal,
            });
            if (signal.aborted) throw abortReason(signal);
            return { directory: JSON.parse(stdout).directory };
          } catch (error) {
            if (!signal.aborted) throw error;
            await runClove(["hook", "opencode-worktree-abort"], {
              stdin: JSON.stringify({ projectDirectory: projectDir, requestId }),
            }).catch((rollbackError) => {
              console.error(`clove: rollback failed for worktree request ${requestId}`, rollbackError);
            });
            throw abortReason(signal);
          }
        },
        async remove({ directory, force }, { signal }) {
          if (signal.aborted) throw abortReason(signal);
          try {
            await runClove(["hook", "opencode-worktree-remove"], {
              stdin: JSON.stringify({ directory, force, projectDirectory: projectDir }),
            });
          } catch (error) {
            if (force || !/has uncommitted changes|contains modified or untracked files/i.test(error?.stderr ?? "")) {
              throw error;
            }
            throw new Worktree.OperationError({ message: error.message, forceRequired: true });
          }
        },
        async list(sourceDirectory, { signal }) {
          const stdout = await runClove(["hook", "opencode-worktree-list"], {
            cwd: sourceDirectory,
            stdin: JSON.stringify({ sourceDirectory }),
            signal,
          });
          return JSON.parse(stdout);
        },
      });
    });
    await ctx.tool.transform((editor) => {
      for (const { args, result = (json) => json, ...tool } of TOOLS) {
        editor.add({
          ...tool,
          async execute(input, { signal }) {
            const output = result(await cloveJson(args(input ?? {}), projectDir, signal));
            return { content: JSON.stringify(output) };
          },
        });
      }
    });
    await ctx.session.hook("context", (event) => {
      event.system.push({ type: "text", text: MANAGED_HINT });
    });
  },
});
