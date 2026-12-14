// Renders every page to static HTML at build time: the landing page and one
// per docs page. The client gets only the small enhancement script, so pages
// read fine with JavaScript off. Then the sitemap and llms.txt.
import { mkdir, readFile, rm, writeFile } from "node:fs/promises";
import { writeLlms } from "./llms.mjs";

const root = new URL("..", import.meta.url);
const { render, routes } = await import(new URL(".ssr/entry-server.js", root).href);
const shell = await readFile(new URL("dist/index.html", root), "utf8");
if (!shell.includes("<!--app-->")) throw new Error("dist/index.html has no <!--app--> marker");

for (const { path, title } of routes) {
  const dir = new URL(`dist${path}`, root);
  await mkdir(dir, { recursive: true });
  const html = shell
    .replace("<!--app-->", render(path))
    .replace(/<title>[^<]*<\/title>/, `<title>${title}</title>`)
    .replace(
      /<link rel="canonical" href="[^"]*"/,
      `<link rel="canonical" href="https://clove.fast${path}"`,
    )
    .replace(
      /<meta property="og:url" content="[^"]*"/,
      `<meta property="og:url" content="https://clove.fast${path}"`,
    );
  await writeFile(new URL("index.html", dir), html);
  console.log(`prerendered ${path}`);
}

const urls = routes.map(({ path }) => `  <url><loc>https://clove.fast${path}</loc></url>`);
await writeFile(
  new URL("dist/sitemap.xml", root),
  `<?xml version="1.0" encoding="UTF-8"?>\n<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">\n${urls.join("\n")}\n</urlset>\n`,
);
await writeLlms(new URL("../", root), new URL("dist/", root));
await rm(new URL(".ssr", root), { recursive: true, force: true });
