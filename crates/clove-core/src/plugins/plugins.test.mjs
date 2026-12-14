// node --test crates/clove-core/src/plugins/plugins.test.mjs
// Loads each plugin against a stubbed host and a fake `clove` on PATH.
import assert from "node:assert/strict";
import { chmodSync, copyFileSync, mkdirSync, mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { test } from "node:test";
import { fileURLToPath, pathToFileURL } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const REFUSAL = "`dirty` has uncommitted changes; commit them, or `clove rm --force dirty`: they go to the trash with the clone (restorable for 1d)";
const CLONE = { name: "feat-x", path: "/r.clove/feat-x/r", branch: "feat/x", head: "abc", dirty: false, ahead: 1, behind: 0, timings: [] };

// What `clove <args>` prints and exits with.
function fakeClove(args, managed) {
  if (args[0] === "hook") return { code: 0, stdout: JSON.stringify({ managed }) };
  if (args[0] === "new") return { code: 0, stdout: JSON.stringify(CLONE) };
  if (args[0] === "ls") return { code: 0, stdout: JSON.stringify([CLONE]) };
  if (args.at(-1) === "dirty" && !args.includes("--force")) return { code: 1, stdout: JSON.stringify({ error: REFUSAL }) };
  return { code: 0, stdout: JSON.stringify({ removed: [args.at(-1)] }) };
}

async function loadOpenCode(managed) {
  const dir = mkdtempSync(join(tmpdir(), "clove-opencode-"));
  const pkg = join(dir, "node_modules/@opencode/plugin");
  mkdirSync(pkg, { recursive: true });
  writeFileSync(join(pkg, "package.json"), JSON.stringify({ name: "@opencode/plugin", type: "module", main: "index.js" }));
  writeFileSync(join(pkg, "index.js"), "export const Plugin = { define: (p) => p }; export const Worktree = { OperationError: class extends Error {} };");
  copyFileSync(join(here, "opencode.js"), join(dir, "clove.js"));
  const bin = join(dir, "bin");
  mkdirSync(bin);
  const log = join(dir, "calls.jsonl");
  writeFileSync(join(bin, "clove"), `#!/usr/bin/env node
const { appendFileSync } = require("node:fs");
const args = process.argv.slice(2);
appendFileSync(${JSON.stringify(log)}, JSON.stringify(args) + "\\n");
const REFUSAL = ${JSON.stringify(REFUSAL)}, CLONE = ${JSON.stringify(CLONE)};
const r = (${fakeClove})(args, ${managed});
process.stdout.write(r.stdout);
process.exit(r.code);
`);
  chmodSync(join(bin, "clove"), 0o755);
  process.env.PATH = `${bin}:${process.env.PATH}`;
  const plugin = (await import(pathToFileURL(join(dir, "clove.js")))).default;
  const tools = {};
  await plugin.setup({
    location: { project: { canonical: dir }, directory: dir },
    worktree: { transform: async (cb) => cb({ add() {} }) },
    tool: { transform: async (cb) => cb({ add: (t) => { tools[t.name] = t; } }) },
    session: { hook: async () => {} },
  });
  const signal = new AbortController().signal;
  const call = async (name, input) => JSON.parse((await tools[name].execute(input, { signal })).content);
  const calls = () => readFileSync(log, "utf8").trim().split("\n").map((l) => JSON.parse(l)).filter((a) => a[0] !== "hook");
  return { tools, call, calls };
}

async function loadPi(managed) {
  const handlers = {};
  const tools = {};
  const execs = [];
  const pi = {
    on: (event, fn) => { handlers[event] = fn; },
    registerTool: (t) => { tools[t.name] = t; },
    exec: async (cmd, args) => {
      assert.equal(cmd, "clove");
      if (args[0] !== "hook") execs.push(args);
      return { stderr: "", ...fakeClove(args, managed) };
    },
  };
  (await import(pathToFileURL(join(here, "pi.js")))).default(pi);
  await handlers.session_start({}, { cwd: "/r" });
  const call = async (name, input) => (await tools[name].execute("id", input, undefined, undefined, { cwd: "/r" })).details;
  return { tools, call, calls: () => execs };
}

for (const [host, load] of [["opencode", loadOpenCode], ["pi", loadPi]]) {
  test(`${host}: no tools outside managed repos`, async () => {
    assert.deepEqual(Object.keys((await load(false)).tools), []);
  });

  test(`${host}: clove_new, clove_list, clove_remove`, async () => {
    const { tools, call, calls } = await load(true);
    assert.deepEqual(Object.keys(tools).sort(), ["clove_list", "clove_new", "clove_remove"]);

    assert.deepEqual(await call("clove_new", { branch: "feat/x", base: "main" }), { path: CLONE.path, name: "feat-x", branch: "feat/x" });
    assert.deepEqual(await call("clove_list", {}), [{ name: "feat-x", branch: "feat/x", path: CLONE.path, dirty: false, ahead: 1, behind: 0 }]);
    await assert.rejects(call("clove_remove", { name: "dirty" }), { message: REFUSAL });
    assert.deepEqual(await call("clove_remove", { name: "dirty", force: true }), { removed: ["dirty"] });

    assert.deepEqual(calls(), [
      ["new", "--json", "--base", "main", "--", "feat/x"],
      ["ls", "--json"],
      ["rm", "--json", "--", "dirty"],
      ["rm", "--json", "--force", "--", "dirty"],
    ]);
  });
}

test("pi: PR attention becomes a message, only when clove has news", async () => {
  const handlers = [];
  let news = "clove: PR #42 for this clone needs attention: CI failing in rust-linux.";
  const pi = {
    on: (event, fn) => { if (event === "before_agent_start") handlers.push(fn); },
    registerTool: () => {},
    exec: async (cmd, args) => {
      if (args[1] === "attention") {
        assert.deepEqual(args, ["hook", "attention", "--agent", "pi", "--dir", "/r"]);
        return { code: 0, stdout: news ? `${news}\n` : "", stderr: "" };
      }
      return { stderr: "", ...fakeClove(args, false) };
    },
  };
  (await import(pathToFileURL(join(here, "pi.js")))).default(pi);
  const results = async () => (await Promise.all(handlers.map((h) => h({ systemPrompt: "" }, { cwd: "/r" })))).filter(Boolean);
  assert.deepEqual(await results(), [{ message: { customType: "clove-attention", content: news, display: true } }]);
  news = "";
  assert.deepEqual(await results(), []);
});

test("pi: the session id goes with clove_new and attention", async () => {
  const handlers = [];
  const tools = {};
  const execs = [];
  const pi = {
    on: (event, fn) => { if (event === "before_agent_start") handlers.push(fn); else if (event === "session_start") handlers.start = fn; },
    registerTool: (t) => { tools[t.name] = t; },
    exec: async (cmd, args) => {
      execs.push(args);
      if (args[1] === "attention") return { code: 0, stdout: "", stderr: "" };
      return { stderr: "", ...fakeClove(args, true) };
    },
  };
  (await import(pathToFileURL(join(here, "pi.js")))).default(pi);
  const ctx = { cwd: "/r", sessionManager: { getSessionId: () => "s9" } };
  await handlers.start({}, ctx);
  await tools.clove_new.execute("id", { branch: "feat/x" }, undefined, undefined, ctx);
  await Promise.all(handlers.map((h) => h({ systemPrompt: "" }, ctx)));
  assert.deepEqual(execs.find((a) => a[0] === "new"), ["new", "--json", "--made-by", "pi:s9", "--", "feat/x"]);
  assert.deepEqual(execs.find((a) => a[1] === "attention"), ["hook", "attention", "--agent", "pi", "--dir", "/r", "--session", "s9"]);
});
