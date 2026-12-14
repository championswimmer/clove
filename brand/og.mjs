// Renders og.html to the site's 1200x630 share image, site/public/og.png.
// Usage (from apps/desktop, which has playwright): node ../../brand/og.mjs
import { createRequire } from "node:module";
import { dirname, join } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

const { chromium } = createRequire(join(process.cwd(), "noop.js"))("playwright");
const dir = dirname(fileURLToPath(import.meta.url));

const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 1200, height: 630 } });
await page.goto(pathToFileURL(join(dir, "og.html")).href, { waitUntil: "networkidle" });
await page.evaluate(() => document.fonts.ready);
await page.screenshot({ path: join(dir, "../site/public/og.png") });
await browser.close();
