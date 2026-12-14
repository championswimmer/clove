// Writes llms.txt (an index, https://llmstxt.org) and llms-full.txt (every doc
// in one file) from the repo's README.md and docs/, so both follow the docs.
import { readdir, readFile, writeFile } from "node:fs/promises";

const REPO = "https://github.com/pierre-borckmans/clove";
const RAW = "https://raw.githubusercontent.com/pierre-borckmans/clove/main";
const SITE = "https://clove.fast";

async function mdFiles(repo, dir) {
  const names = await readdir(new URL(`${dir}/`, repo));
  return names
    .filter((n) => n.endsWith(".md"))
    .sort()
    .map((n) => `${dir}/${n}`);
}

/** Drops what only makes sense on GitHub: the logo, badges and back links. */
function tidy(md) {
  return md
    .replace(/<picture>[\s\S]*?<\/picture>\s*/g, "")
    .split("\n")
    .filter((l) => !/^\[!\[/.test(l) && !/^\[← README\]/.test(l))
    .join("\n")
    .trim();
}

/** Relative links and images become GitHub URLs, outside code blocks. */
function absolute(md, file) {
  const base = `${REPO}/blob/main/${file}`;
  return md
    .split(/(^```[\s\S]*?^```)/m)
    .map((part, i) =>
      i % 2
        ? part
        : part.replace(/(\]\()([^)\s]+)/g, (all, open, href) =>
            /^[a-z]+:|^#/i.test(href) ? all : open + new URL(href, base).href,
          ),
    )
    .join("");
}

const title = (md) => md.match(/^# (.+)$/m)?.[1].trim() ?? "";

/** The intro's first sentence, links reduced to their text, or else the page's sections. */
function summary(md) {
  const body = tidy(md).replace(/^# .*\n/, "");
  const intro = body.split(/^## /m)[0];
  const para = intro
    .split(/\n\s*\n/)
    .find((p) => /^[A-Za-z`*]/.test(p) && !/^```|^[^\n]{0,40}:$|^Generated from/.test(p));
  if (!para) {
    const sections = [...body.matchAll(/^## (.+)$/gm)].map((m) => m[1]);
    return sections.length ? `Sections: ${sections.join(", ")}.` : "";
  }
  const text = para
    .replace(/\[([^\]]+)\]\([^)]+\)/g, "$1")
    .replace(/\*\*/g, "")
    .replace(/\s+/g, " ");
  return text.match(/^.+?[.:](?=\s|$)/)?.[0].replace(/:$/, ".") ?? text;
}

export async function writeLlms(repo, dist) {
  const readme = await readFile(new URL("README.md", repo), "utf8");
  const docs = await mdFiles(repo, "docs");
  const design = await mdFiles(repo, "docs/design");
  const reference = await mdFiles(repo, "docs/reference");
  const read = (f) => readFile(new URL(f, repo), "utf8");

  const link = async (f) => {
    const md = await read(f);
    const slug = f.match(/^docs\/([\w-]+)\.md$/)?.[1];
    const web = slug && (await pageExists(dist, slug)) ? `Web: ${SITE}/docs/${slug}/` : "";
    const about = [summary(md), web].filter(Boolean).join(" ");
    return `- [${title(md)}](${RAW}/${f})${about ? `: ${about}` : ""}`;
  };

  const install = readme.match(/^## Install[\s\S]*?```\n([^\n]+)/m)?.[1].trim();
  const index = [
    "# clove",
    "",
    `> ${summary(readme)}`,
    "",
    "clove makes copy-on-write git worktrees from one warm golden image per repo, so a new worktree has its dependencies installed, its dev shell warmed and its ignored local files (like `.env`) already in place. It is built for running several coding agents (Claude Code, Codex, OpenCode, Pi) in parallel on one repo.",
    "",
    `- Install: \`${install}\``,
    "- Platforms: macOS (APFS) and Linux (btrfs); CLI, terminal UI and desktop app",
    `- Source: ${REPO} (MIT)`,
    `- Website and docs: ${SITE}`,
    `- Everything below in one file: ${SITE}/llms-full.txt`,
    "",
    "## Docs",
    "",
    `- [README](${RAW}/README.md): ${summary(readme)} Web: ${SITE}/docs/`,
    ...(await Promise.all(docs.map(link))),
    "",
    "## Reference",
    "",
    ...(await Promise.all(reference.map(link))),
    "",
    "## Optional",
    "",
    ...(await Promise.all(design.map(link))),
    `- [Contributing](${RAW}/CONTRIBUTING.md): building, testing and extending clove.`,
    "",
  ].join("\n");
  await writeFile(new URL("llms.txt", dist), index);

  const files = ["README.md", ...docs, ...design, ...reference];
  const full = await Promise.all(
    files.map(
      async (f) => `File: ${f} (${REPO}/blob/main/${f})\n\n${absolute(tidy(await read(f)), f)}\n`,
    ),
  );
  await writeFile(new URL("llms-full.txt", dist), full.join("\n---\n\n"));
  console.log(`wrote llms.txt and llms-full.txt (${files.length} files)`);
}

async function pageExists(dist, slug) {
  try {
    await readFile(new URL(`docs/${slug}/index.html`, dist));
    return true;
  } catch {
    return false;
  }
}
