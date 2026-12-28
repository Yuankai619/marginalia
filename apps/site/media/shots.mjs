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
const narrow = [480, 1000];
/**
 * Scene, window size and, for a part of it, the elements it has to hold and the room around them. Whole elements only:
 * a clip at a fixed place cuts through whatever happens to be there.
 */
const shots = {
  poster: ["read", [1296, 780]],
  "poster-mobile": ["read", [358, 640]],
  "case-handout": ["handout", narrow, [["p", "月球不發光"], [".figure"]], 12],
  "case-replay": ["replay", wide, [["aside:has(video)"]], -4],
  "case-record": ["record", narrow, [["section > .bg-card"]], 14],
  "case-meeting": [
    "meeting",
    narrow,
    [["video"], ["meter[aria-label=共享聲音]"]],
    12,
  ],
  "case-speakers": ["speakers", narrow, [["h2", "逐字稿"], ["ol"]], 14],
  "case-slides": [
    "slides",
    wide,
    [
      ["p.nums", "第 1 頁"],
      [".alert", "本頁課堂未講解"],
      [".alert", "望遠鏡最重要"],
    ],
    16,
  ],
  "case-export": [
    "export",
    narrow,
    [["[role=dialog] h2"], ["[role=dialog] fieldset"]],
    12,
  ],
  "case-voiceprint": [
    "voiceprint",
    narrow,
    [["[role=dialog] h2"], ["[role=dialog] form"]],
    14,
  ],
};

async function open(dark, [width, height], scene, scale = 2) {
  const page = await browser.newPage({
    viewport: { width, height },
    deviceScaleFactor: scale,
    colorScheme: dark ? "dark" : "light",
  });
  page.setDefaultTimeout(10_000);
  await serve(page, files, (url) => {
    throw new Error(`Unexpected request: ${url}`);
  });
  await page.addInitScript(() =>
    addEventListener("message", ({ data }) => {
      window.up ||= data.demo === "open";
    }),
  );
  await page.goto(
    `${base}demo/?scene=${scene}&theme=${dark ? "dark" : "light"}`,
  );
  await page.waitForFunction(() => window.up);
  await page.waitForTimeout(scene === "replay" ? 4500 : 1500);
  // Both meters in full swing.
  if (scene === "meeting")
    await page.waitForFunction(() =>
      [...document.querySelectorAll("meter")].every((node) => node.value > 40),
    );
  return page;
}

async function around(page, parts, room) {
  const boxes = await Promise.all(
    parts.map(([selector, hasText]) =>
      page.locator(selector, { hasText }).first().boundingBox(),
    ),
  );
  const x = Math.min(...boxes.map((box) => box.x)) - room;
  const y = Math.min(...boxes.map((box) => box.y)) - room;
  const right = Math.max(...boxes.map((box) => box.x + box.width)) + room;
  const bottom = Math.max(...boxes.map((box) => box.y + box.height)) + room;
  return { x, y, width: right - x, height: bottom - y };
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
    Object.entries(shots).map(async ([name, [scene, size, parts, room]]) => {
      const page = await open(dark, size, scene, parts ? 2.5 : 2);
      const file = `${name}${dark ? "-dark" : ""}`;
      const png = join(temp, `${file}.png`);
      await page.screenshot({
        path: png,
        clip: parts && (await around(page, parts, room)),
      });
      webp(png, file);
      await page.close();
    }),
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
