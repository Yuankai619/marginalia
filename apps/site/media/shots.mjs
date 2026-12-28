// Takes the landing page's pictures from the built demo, so they never drift from it: node media/shots.mjs
// Run it after a change to the look of the demo, then build again.
import { execFileSync } from "node:child_process";
import { mkdtemp, rm } from "node:fs/promises";
import { homedir } from "node:os";
import { join } from "node:path";
import { chromium } from "playwright";
import { en, zh } from "../content.mjs";
import { base, serve, siteFiles } from "./serve.mjs";

const assets = join(import.meta.dirname, "../assets");
const temp = await mkdtemp(
  join(
    process.env.XDG_CACHE_HOME ?? join(homedir(), ".cache"),
    "marginalia-shots-",
  ),
);
const files = siteFiles();
const browser = await chromium.launch();

const wide = [1180, 780];
const part = [480, 320];
/** Scene, window size, and either a part of it or what to scroll to first. Small, to stay readable on a phone. */
const shots = {
  poster: ["read", [1296, 780]],
  "poster-mobile": ["read", [358, 640]],
  "case-handout": ["handout", part, { to: "重點" }],
  "case-replay": ["replay", wide, { clip: [700, 455] }],
  "case-record": ["record", part, { to: "新增錄製" }],
  "case-meeting": ["meeting", part, { to: "麥克風" }],
  "case-speakers": ["speakers", part, { to: "逐字稿" }],
  "case-slides": ["slides", wide, { clip: [700, 48] }],
  "case-export": ["export", [480, 620], { clip: [0, 45] }],
  "case-voiceprint": ["voiceprint", [480, 360], { clip: [0, 20] }],
};

async function open(dark, [width, height], scene, scale = 2) {
  const page = await browser.newPage({
    viewport: { width, height },
    deviceScaleFactor: scale,
    colorScheme: dark ? "dark" : "light",
  });
  await serve(page, files, (url) => {
    throw new Error(`Unexpected request: ${url}`);
  });
  await page.addInitScript(() =>
    addEventListener("message", ({ data }) => {
      window.last = data.demo ?? window.last;
    }),
  );
  await page.goto(`${base}demo/?theme=${dark ? "dark" : "light"}`);
  await page.waitForFunction(() => window.last === "ready");
  await page.evaluate((id) => postMessage({ open: id }), scene);
  await page.waitForFunction(() => window.last === "open");
  await page.waitForTimeout(scene === "replay" ? 4500 : 1500);
  return page;
}

const webp = (png, name) =>
  execFileSync("ffmpeg", [
    "-v",
    "error",
    "-y",
    "-i",
    png,
    "-quality",
    "78",
    join(assets, `${name}.webp`),
  ]);

await Promise.all(
  [false, true].flatMap((dark) =>
    Object.entries(shots).map(
      async ([name, [scene, size, { clip, to } = {}]]) => {
        const page = await open(
          dark,
          size,
          scene,
          name.startsWith("case") ? 2.5 : 2,
        );
        if (to) {
          // Below the app's bar, which stays on top.
          await page
            .getByText(to, { exact: true })
            .first()
            .evaluate((node) => {
              node.scrollIntoView({ block: "start" });
              document.scrollingElement.scrollTop -= 62;
            });
          await page.waitForTimeout(300);
        }
        const file = `${name}${dark ? "-dark" : ""}`;
        const png = join(temp, `${file}.png`);
        await page.screenshot({
          path: png,
          clip: clip && { x: clip[0], y: clip[1], width: 480, height: 320 },
        });
        webp(png, file);
        await page.close();
      },
    ),
  ),
);

// The picture shown when the page is shared.
const reader = await open(false, [1000, 620], "read");
const app = (await reader.screenshot()).toString("base64");
const mark = `${base}assets/mark.svg`;
for (const page of [zh, en]) {
  const card = await browser.newPage({
    viewport: { width: 1200, height: 630 },
  });
  await serve(card, files, () => {});
  await card.goto(base + page.path);
  await card.evaluate(
    ([headline, picture, logo]) => {
      document.documentElement.dataset.theme = "light";
      document.body.innerHTML = `<div style="position:relative;height:630px;overflow:hidden;padding:44px 56px">
        <p style="display:flex;align-items:center;gap:12px;font-size:28px;font-weight:670;color:var(--ink)"><img src="${logo}" width="38">Marginalia</p>
        <h1 style="font-size:66px;margin-top:10px;max-width:none">${headline}</h1>
        <img src="data:image/png;base64,${picture}" style="position:absolute;left:56px;top:214px;width:1088px;border-radius:14px;border:1px solid #0003;box-shadow:0 20px 50px -20px #132f2966"></div>`;
    },
    [page.headline.replaceAll(/<\/?span>/g, ""), app, mark],
  );
  await card.evaluate(() => document.fonts.ready);
  await card.waitForTimeout(500);
  await card.screenshot({
    path: join(assets, `share-${page.lang}.jpg`),
    type: "jpeg",
    quality: 82,
  });
}
await browser.close();
await rm(temp, { recursive: true });
