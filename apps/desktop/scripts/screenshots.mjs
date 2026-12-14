// Screenshots of the browser build (mock backend), light and dark.
// Start `pnpm dev` first, then: node scripts/screenshots.mjs [baseUrl] [only]
// With --site, the dark 1440x900 shots clove.fast shows, into site/public/shots.
import { mkdirSync } from "node:fs";
import { chromium } from "playwright";

const site = process.argv.includes("--site");
const args = process.argv.slice(2).filter((a) => a !== "--site");
const base = args[0] ?? "http://localhost:1420";
const only = site ? "repo,trash,sessions,machines,disk" : args[1];
// Site file names that predate the app-<name> pattern.
const siteNames = { disk: "disk-usage.png" };
// Site shots that use a smaller window, to read at the site's width.
const siteSmall = ["trash", "machines", "disk"];
const out = new URL(site ? "../../../site/public/shots/" : "../screenshots/", import.meta.url).pathname;
mkdirSync(out, { recursive: true });

const MONO = "#/repo/mono-3fa81c02";
const wait = (ms) => new Promise((r) => setTimeout(r, ms));

const shots = {
  repo: async (p) => {
    await p.goto(`${base}/?theme=${p.theme}${MONO}`);
    await p.getByRole("button", { name: "List", exact: true }).click();
    await p.waitForSelector("text=Golden image");
    await wait(400);
  },
  map: async (p) => {
    await p.goto(`${base}/?theme=${p.theme}${MONO}`);
    await p.getByRole("button", { name: "Clone feat-onboarding-checklist", exact: true }).waitFor();
    await p.getByRole("button", { name: "Fit map", exact: true }).click();
    await p.getByRole("button", { name: "Clone feat-onboarding-checklist", exact: true }).click();
    await wait(300);
  },
  diff: async (p) => {
    await p.goto(`${base}/?theme=${p.theme}${MONO}/diff/feat-onboarding-checklist`);
    await p.waitForSelector("text=session.ts");
    await wait(900);
  },
  "new-clone": async (p) => {
    await shots.repo(p);
    await p.keyboard.press("Meta+n");
    await wait(250);
    await p.keyboard.type("feat/search", { delay: 20 });
    await wait(300);
  },
  palette: async (p) => {
    await shots.repo(p);
    await p.keyboard.press("Meta+k");
    await wait(200);
    await p.keyboard.type("bill", { delay: 20 });
    await wait(250);
  },
  progress: async (p) => {
    await shots.repo(p);
    await p.getByRole("button", { name: "Refresh", exact: true }).click();
    await wait(5200);
  },
  "new-clone-done": async (p) => {
    await shots.repo(p);
    await p.keyboard.press("Meta+n");
    await wait(200);
    await p.keyboard.type("chore/bump-deps", { delay: 10 });
    await p.keyboard.press("Enter");
    await wait(1500);
  },
  remove: async (p) => {
    await shots.repo(p);
    await p.getByText("feat-billing-v2", { exact: true }).click();
    await p.keyboard.press("Meta+Backspace");
    await wait(300);
  },
  "row-menu": async (p) => {
    await shots.repo(p);
    await p.getByText("fix-cache-stampede", { exact: true }).click();
    await p.getByRole("option", { selected: true }).getByRole("button", { name: "More actions" }).click();
    await wait(250);
  },
  empty: async (p) => {
    await p.goto(`${base}/?theme=${p.theme}#/repo/site-0b7e55a1`);
    await p.getByRole("button", { name: "List", exact: true }).click();
    await p.waitForSelector("text=No clones yet");
    await wait(300);
  },
  doctor: async (p) => {
    await p.goto(`${base}/?theme=${p.theme}#/doctor`);
    await p.waitForSelector("text=This Mac");
    await wait(500);
  },
  cleanup: async (p) => {
    await p.goto(`${base}/?theme=${p.theme}#/cleanup`);
    await p.waitForSelector('text="Merged clones"');
    await wait(400);
  },
  settings: async (p) => {
    await shots.repo(p);
    await p.getByRole("link", { name: /^Settings/ }).click();
    await p.waitForSelector("text=~/.config/clove/repos/mono.toml");
    await wait(400);
  },
  "add-repo": async (p) => {
    await shots.repo(p);
    await p.keyboard.press("Meta+o");
    await p.getByRole("button", { name: "Build golden image" }).click();
    await wait(4200);
  },
  trash: async (p) => {
    await p.goto(`${base}/?theme=${p.theme}#/trash`);
    await p.waitForSelector("text=agent-parser");
    await wait(400);
  },
  disk: async (p) => {
    await p.goto(`${base}/?theme=${p.theme}${MONO}`);
    await p.getByRole("button", { name: "Disk", exact: true }).click();
    await p.waitForSelector("text=Where it goes");
    await wait(500);
  },
  "disk-all": async (p) => {
    await p.goto(`${base}/?theme=${p.theme}#/disk`);
    await p.waitForSelector("text=~/.clove");
    await wait(500);
  },
  history: async (p) => {
    await p.goto(`${base}/?theme=${p.theme}#/history`);
    await p.waitForSelector("text=Clone timings");
    await wait(400);
  },
  sessions: async (p) => {
    await p.goto(`${base}/?theme=${p.theme}${MONO}/sessions/feat-onboarding-checklist`);
    await p.waitForSelector("text=Agent sessions in");
    await wait(1200);
  },
  popover: async (p) => {
    await p.setViewportSize({ width: 360, height: 520 });
    await p.goto(`${base}/?theme=${p.theme}#/popover`);
    await p.waitForSelector("text=fix-cache-stampede");
    await p.getByText("fix-cache-stampede", { exact: true }).hover();
    await wait(300);
  },
  // Last: the machine it picks stays picked for later shots.
  machines: async (p) => {
    await p.goto(`${base}/?theme=${p.theme}#/`);
    await p.getByText("homelab", { exact: true }).first().click();
    await p.getByText("clove", { exact: true }).first().waitFor();
    await p.getByText("clove", { exact: true }).first().click();
    await p.getByRole("button", { name: "Map", exact: true }).click();
    await wait(600);
    const options = p.locator('[aria-label="homelab options"]');
    await options.locator("..").hover();
    await options.click();
    await p.getByRole("menuitem", { name: /Edit/ }).click();
    await p.waitForSelector("text=Edit homelab");
    await p.evaluate(() => document.activeElement?.blur());
    await wait(400);
  },
};

const browser = await chromium.launch();
for (const theme of site ? ["dark"] : ["light", "dark"]) {
  const ctx = await browser.newContext({
    viewport: site ? { width: 1440, height: 900 } : { width: 1180, height: 760 },
    deviceScaleFactor: 2,
    colorScheme: theme,
  });
  for (const [name, run] of Object.entries(shots)) {
    if (only && !only.split(",").includes(name)) continue;
    const page = await ctx.newPage();
    page.theme = theme;
    page.on("pageerror", (e) => console.error(`[${name}/${theme}]`, e.message));
    if (site && siteSmall.includes(name)) await page.setViewportSize({ width: 1180, height: 660 });
    await run(page);
    // Toasts (the mock's "update available") would cover part of the shot.
    if (site) await page.addStyleTag({ content: "[data-sonner-toaster]{display:none!important}" });
    const file = site ? (siteNames[name] ?? `app-${name}.png`) : `${name}-${theme}.png`;
    await page.screenshot({ path: `${out}${file}` });
    console.log(file);
    await page.close();
  }
  await ctx.close();
}
await browser.close();
