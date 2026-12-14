// Managed by clove (`clove agents install`; `clove agents remove` removes this file).
const MANAGED_HINT = "This repository is managed by clove. Use `clove new <branch> --json` instead of `git worktree add`, and run `clove guide` for commands.";

const TOOLS = [
  {
    name: "clove_new",
    label: "clove new",
    description: "Create a clove clone: a git worktree with dependencies installed, ready in about a second. Use it instead of `git worktree add`. Returns the clone's path, name and branch.",
    parameters: {
      type: "object",
      properties: {
        branch: { type: "string", description: "Branch to check out, created from base if it does not exist. `pr:123` checks out pull request 123. Omit for a generated name." },
        base: { type: "string", description: "Start point for a new branch." },
      },
      additionalProperties: false,
    },
    args: ({ branch, base }, ctx) => [
      "new", "--json",
      ...madeBy(ctx),
      ...(base ? ["--base", base] : []),
      ...(branch ? ["--", branch] : []),
    ],
    result: ({ path, name, branch }) => ({ path, name, branch }),
  },
  {
    name: "clove_list",
    label: "clove ls",
    description: "List this repo's clove clones: name, branch, path and git state.",
    parameters: { type: "object", properties: {}, additionalProperties: false },
    args: () => ["ls", "--json"],
    result: (clones) => clones.map(({ name, branch, path, dirty, ahead, behind }) => ({ name, branch, path, dirty, ahead, behind })),
  },
  {
    name: "clove_remove",
    label: "clove rm",
    description: "Remove a clove clone by name, with its branch unless that holds unpushed work. Remove only clones you made. Refuses a clone with uncommitted changes.",
    parameters: {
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

function sessionId(ctx) {
  try {
    return ctx?.sessionManager?.getSessionId?.() || "";
  } catch {
    return "";
  }
}

// So the session hears when the PR of a clone it made is merged, wherever it works.
const madeBy = (ctx) => (sessionId(ctx) ? ["--made-by", `pi:${sessionId(ctx)}`] : []);

async function isManaged(pi, cwd) {
  try {
    const res = await pi.exec("clove", ["hook", "check"], { cwd, timeout: 3000 });
    return res.code === 0 && JSON.parse(res.stdout)?.managed === true;
  } catch {
    return false;
  }
}

// With --json, clove reports failures on stdout as {"error": "..."}.
async function cloveJson(pi, args, cwd, signal) {
  const res = await pi.exec("clove", args, { cwd, signal });
  let json;
  try {
    json = JSON.parse(res.stdout);
  } catch {}
  if (res.code !== 0) throw new Error(json?.error ?? (res.stderr.trim() || `clove exited (${res.code})`));
  return json;
}

function registerTools(pi) {
  for (const { args, result = (json) => json, ...tool } of TOOLS) {
    pi.registerTool({
      ...tool,
      async execute(_id, params, signal, _onUpdate, ctx) {
        const details = result(await cloveJson(pi, args(params ?? {}, ctx), ctx.cwd, signal));
        return { content: [{ type: "text", text: JSON.stringify(details) }], details };
      },
    });
  }
}

export default function (pi) {
  let registered = false;
  pi.on("session_start", async (_event, ctx) => {
    if (registered || !await isManaged(pi, ctx.cwd)) return;
    registered = true;
    registerTools(pi);
  });

  pi.on("before_agent_start", async (event, ctx) => {
    if (!await isManaged(pi, ctx.cwd)) return;
    const opts = event.systemPromptOptions;
    if (opts && opts.forceSystemPrompt === undefined && !opts.customPrompt && Array.isArray(opts.promptGuidelines)) {
      if (!opts.promptGuidelines.includes(MANAGED_HINT)) opts.promptGuidelines.push(MANAGED_HINT);
    } else if (opts && opts.forceSystemPrompt === undefined && opts.customPrompt) {
      const existing = opts.appendSystemPrompt ?? "";
      if (!existing.includes(MANAGED_HINT)) {
        opts.appendSystemPrompt = existing ? `${existing}\n\n${MANAGED_HINT}` : MANAGED_HINT;
      }
    } else if (typeof event.systemPrompt === "string" && !event.systemPrompt.includes(MANAGED_HINT)) {
      return { systemPrompt: `${event.systemPrompt}\n\n${MANAGED_HINT}` };
    }
  });

  // PR attention: once per change, a line about the PR of this clone or of
  // one this session made (failing checks, requested changes, conflicts,
  // merged, closed), read from clove's cache.
  pi.on("before_agent_start", async (_event, ctx) => {
    const id = sessionId(ctx);
    try {
      const res = await pi.exec("clove", ["hook", "attention", "--agent", "pi", "--dir", ctx.cwd, ...(id ? ["--session", id] : [])], {
        cwd: ctx.cwd,
        timeout: 3000,
      });
      const text = res.code === 0 ? res.stdout.trim() : "";
      if (text) return { message: { customType: "clove-attention", content: text, display: true } };
    } catch {
      // clove missing or slow: say nothing.
    }
  });
}
