// Draws the demo's slides and the silent recordings that go with them. Run by hand after changing a slide:
//   node media/slides.mjs      (needs Chromium from Playwright, ffmpeg with VP9 and the Noto CJK fonts)
import { execFileSync } from "node:child_process";
import { mkdir, mkdtemp, rm, writeFile } from "node:fs/promises";
import { homedir } from "node:os";
import { join } from "node:path";
import { chromium } from "playwright";

const out = join(import.meta.dirname, "../demo/public/files/astronomy");
const cache = join(homedir(), ".cache");
await mkdir(cache, { recursive: true });
const temp = await mkdtemp(join(cache, "marginalia-slides-"));

let seed = 7;
const random = () => {
  seed = (seed * 16807) % 2147483647;
  return seed / 2147483647;
};
const stars = (n) =>
  Array.from({ length: n }, () => {
    const r = random() ** 3 * 1.8 + 0.5;
    return `<circle cx="${(random() * 1280).toFixed()}" cy="${(random() * 720).toFixed()}" r="${r.toFixed(1)}" fill="#fff" opacity="${(0.25 + random() * 0.6).toFixed(2)}"/>`;
  }).join("");

let clip = 0;
/** `lit` from 0 (new) to 1 (full); `side` is where the bright edge is. */
function moon(x, y, r, lit, side = "right", tint = "#f6e3a8") {
  const id = `m${++clip}`;
  const bulge = Math.abs(lit * 2 - 1) * r;
  const inner = lit > 0.5 ? 1 : 0;
  const path = `M0 ${-r}A${r} ${r} 0 0 1 0 ${r}A${bulge} ${r} 0 0 ${inner} 0 ${-r}`;
  const craters = Array.from({ length: 26 }, () => {
    const a = random() * 6.28;
    const d = Math.sqrt(random()) * r;
    return `<circle cx="${(Math.cos(a) * d).toFixed(1)}" cy="${(Math.sin(a) * d).toFixed(1)}" r="${(r * (0.04 + random() * 0.16)).toFixed(1)}" fill="#5d5a4c" opacity=".16"/>`;
  }).join("");
  const face =
    lit >= 1
      ? `<circle r="${r}" fill="${tint}"/>`
      : `<path d="${path}" fill="${tint}" ${side === "left" ? 'transform="scale(-1 1)"' : ""}/>`;
  return `<g transform="translate(${x} ${y})"><clipPath id="${id}"><circle r="${r}"/></clipPath>
    <g clip-path="url(#${id})"><circle r="${r}" fill="#31415e"/>${face}${craters}</g>
    <circle r="${r}" fill="none" stroke="#8fa3c4" stroke-width="1.5" opacity=".7"/></g>`;
}
const text = (x, y, size, value, more = "") =>
  `<text x="${x}" y="${y}" font-size="${size}" ${more}>${value}</text>`;
const middle = 'text-anchor="middle"';
const soft = 'fill="#c6d3ea"';
const serif = 'font-family="Noto Serif CJK TC" font-weight="600"';
const heading = (title, english) =>
  text(640, 118, 62, title, `${middle} ${serif}`) +
  text(
    640,
    168,
    28,
    english,
    `${middle} ${soft} font-family="Noto Serif CJK TC"`,
  );
const arrow = (d, color = "#f3d27a") =>
  `<path d="${d}" fill="none" stroke="${color}" stroke-width="4" marker-end="url(#tip)"/>`;
const sun = (x, y, r) =>
  `<circle cx="${x}" cy="${y}" r="${r * 1.35}" fill="#ffd978" opacity=".18"/><circle cx="${x}" cy="${y}" r="${r}" fill="#ffd978"/>`;
const earth = (x, y, r) =>
  `<circle cx="${x}" cy="${y}" r="${r}" fill="#3f8fbf"/><path d="M${x - r * 0.6} ${y - r * 0.2}q${r * 0.4} ${-r * 0.5} ${r * 0.8} ${-r * 0.2}t${r * 0.1} ${r * 0.6}q${-r * 0.5} ${r * 0.5} ${-r * 0.9} 0z" fill="#79b98a"/>`;

const NIGHT = ["#0b1c3f", "#1f3f63"];
const slides = {
  moon: [
    [
      NIGHT,
      `${moon(960, 360, 235, 0.72)}
      ${text(110, 300, 84, "月球與地球", serif)}
      ${text(110, 356, 32, "The Earth and the Moon", `${soft} font-family="Noto Serif CJK TC"`)}
      ${text(110, 470, 34, "平均距離 38 萬公里")}
      ${text(110, 524, 34, "光要走 1.3 秒")}`,
    ],
    [
      ["#0d2b33", "#1d5257"],
      `${heading("月光從哪裡來？", "Reflected sunlight")}
      ${sun(150, 420, 110)}
      ${[340, 400, 460, 520].map((y) => arrow(`M300 ${y}H${y === 340 || y === 520 ? 760 : 730}`)).join("")}
      ${moon(890, 430, 130, 0.5, "left")}
      ${text(520, 610, 34, "太陽光", middle)}
      ${text(890, 628, 34, "永遠有半邊是亮的", middle)}`,
    ],
    [
      NIGHT,
      `${heading("月相為什麼會變？", "Phases of the Moon")}
      <path d="M60 480Q640 260 1220 480" fill="none" stroke="#8fa3c4" stroke-dasharray="7 9" stroke-width="2"/>
      ${[
        ["眉月", 0.2, "right"],
        ["上弦月", 0.5, "right"],
        ["盈凸月", 0.78, "right"],
        ["滿月", 1, "right"],
        ["虧凸月", 0.78, "left"],
        ["下弦月", 0.5, "left"],
        ["殘月", 0.2, "left"],
      ]
        .map(([name, lit, side], i) => {
          const x = 130 + i * 170;
          const y = 442 - 70 * Math.sin((Math.PI * (i + 0.6)) / 7.2);
          return moon(x, y, 70, lit, side) + text(x, y + 118, 32, name, middle);
        })
        .join("")}
      ${arrow("M480 640H790", "#c6d3ea")}
      ${text(640, 690, 28, "一輪 29.5 天", `${middle} ${soft}`)}`,
    ],
    [
      ["#141a44", "#2d3a70"],
      `${heading("上弦與下弦", "First and last quarter")}
      ${moon(380, 370, 130, 0.5, "right")}${moon(900, 370, 130, 0.5, "left")}
      ${text(380, 566, 42, "上弦月", `${middle} ${serif}`)}${text(900, 566, 42, "下弦月", `${middle} ${serif}`)}
      ${text(380, 618, 32, "傍晚在最高點", `${middle} ${soft}`)}${text(900, 618, 32, "清晨在最高點", `${middle} ${soft}`)}
      ${text(640, 684, 24, "在台灣看到的方向", `${middle} ${soft}`)}`,
    ],
    [
      ["#2b1430", "#5a2b45"],
      `${heading("月食的條件", "Lunar eclipse")}
      <path d="M560 340L1240 392V448L560 500Z" fill="#0d0713" opacity=".6"/>
      ${sun(140, 420, 100)}${earth(560, 420, 80)}
      ${moon(980, 420, 40, 1, "right", "#d9694a")}
      <path d="M860 300Q1010 420 1110 560" fill="none" stroke="#e7c4d4" stroke-width="3" stroke-dasharray="8 8"/>
      ${text(140, 590, 34, "太陽", middle)}${text(560, 590, 34, "地球", middle)}${text(960, 530, 34, "月球", middle)}
      ${text(640, 678, 32, "軌道傾斜約 5°，多數滿月會錯過影子", `${middle} ${soft}`)}`,
    ],
    [
      ["#0c2b27", "#1f5a4c"],
      `${heading("夜空觀測練習", "Observing the night sky")}
      ${[0.18, 0.28, 0.38, 0.5, 0.62].map((lit, i) => moon(200 + i * 220, 350, 68, lit) + text(200 + i * 220, 470, 32, `第 ${i + 1} 天`, middle)).join("")}
      ${text(640, 580, 36, "同一時間，同一地點，連續五天", middle)}
      ${text(640, 638, 32, "記下亮面方向、方位和天氣", `${middle} ${soft}`)}`,
    ],
  ],
  telescope: [
    [
      ["#15202b", "#30495a"],
      `${heading("口徑決定看得多暗", "Aperture")}
      ${[
        [250, 45, "50 mm", "1 倍"],
        [560, 90, "100 mm", "4 倍"],
        [960, 180, "200 mm", "16 倍"],
      ]
        .map(
          ([x, r, size, light]) =>
            `<circle cx="${x}" cy="400" r="${r}" fill="#a9cbe0" opacity=".85"/><circle cx="${x}" cy="400" r="${r}" fill="none" stroke="#fff" stroke-width="3"/>${text(x, 636, 34, size, middle)}${text(x, 684, 32, light, `${middle} ${soft}`)}`,
        )
        .join("")}`,
    ],
    [
      ["#1d1b33", "#45406b"],
      `${heading("倍率怎麼算", "Magnification")}
      ${text(640, 320, 52, "倍率 = 物鏡焦距 ÷ 目鏡焦距", `${middle} ${serif}`)}
      ${text(640, 450, 42, "1000 mm ÷ 25 mm = 40 倍", middle)}
      ${text(640, 526, 42, "1000 mm ÷ 10 mm = 100 倍", middle)}
      ${text(640, 640, 32, "倍率越高，畫面越暗", `${middle} ${soft}`)}`,
    ],
    [
      ["#10242c", "#28525a"],
      `${heading("選地點和時間", "When and where")}
      ${moon(300, 410, 140, 0.55)}
      ${["看月球：弦月前後，坑洞最立體", "看星雲：找沒有光害的地方", "提早半小時把望遠鏡放到室外"].map((line, i) => text(520, 340 + i * 90, 38, line)).join("")}`,
    ],
  ],
};

const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 1280, height: 720 } });
const frames = [];
for (const [deck, list] of Object.entries(slides)) {
  const folder = join(out, "generated/decks", deck, "slides");
  await mkdir(folder, { recursive: true });
  for (const [i, [[from, to], art]] of list.entries()) {
    await page.setContent(`<style>*{margin:0}svg{display:block;fill:#fff;font-family:"Noto Sans CJK TC"}</style>
      <svg width="1280" height="720" viewBox="0 0 1280 720"><defs><linearGradient id="bg" x1="0" y1="1" x2=".6" y2="0"><stop stop-color="${to}"/><stop offset="1" stop-color="${from}"/></linearGradient>
      <marker id="tip" viewBox="0 0 10 10" refX="7" refY="5" markerWidth="5" markerHeight="5" orient="auto"><path d="M1 1L8 5L1 9" fill="none" stroke="context-stroke" stroke-width="2"/></marker></defs>
      <rect width="1280" height="720" fill="url(#bg)"/>${stars(110)}${art}</svg>`);
    const name = String(i + 1).padStart(3, "0");
    const png = join(temp, `${deck}-${name}.png`);
    await page.screenshot({ path: png });
    execFileSync("ffmpeg", [
      "-v",
      "error",
      "-y",
      "-i",
      png,
      "-quality",
      "82",
      join(folder, `${name}.webp`),
    ]);
    if (deck === "moon") frames.push(png);
    if (i === 0) {
      const thumbs = join(out, "generated/decks", deck, "thumbs");
      await mkdir(thumbs, { recursive: true });
      execFileSync("ffmpeg", [
        "-v",
        "error",
        "-y",
        "-i",
        png,
        "-vf",
        "scale=480:-1",
        "-quality",
        "80",
        join(thumbs, `${name}.webp`),
      ]);
    }
  }
}
await page.setContent(
  `<body style="margin:0;background:#20292b;color:#fff;font:28px 'Noto Sans CJK TC'"><div style="height:360px;display:grid;place-content:center;text-align:center">示範的線上會議<br>沒有聲音</div>`,
);
await page.setViewportSize({ width: 640, height: 360 });
const meeting = join(temp, "meeting.png");
await page.screenshot({ path: meeting });
await browser.close();

// One picture a second is all these need; a key picture every ten seconds keeps seeking quick.
const materials = join(out, "materials");
await mkdir(materials, { recursive: true });
const lengths = [42, 78, 60, 66, 72, 42];
const list = join(temp, "list.txt");
await writeFile(
  list,
  `${frames.map((file, i) => `file '${file}'\nduration ${lengths[i]}`).join("\n")}\nfile '${frames.at(-1)}'\n`,
);
const vp9 = [
  "-c:v",
  "libvpx-vp9",
  "-crf",
  "40",
  "-b:v",
  "0",
  "-g",
  "10",
  "-pix_fmt",
  "yuv420p",
  "-an",
];
execFileSync("ffmpeg", [
  "-v",
  "error",
  "-y",
  "-f",
  "concat",
  "-safe",
  "0",
  "-i",
  list,
  "-vf",
  "fps=1,scale=640:360",
  "-t",
  "360",
  ...vp9,
  join(materials, "lecture-03.webm"),
]);
execFileSync("ffmpeg", [
  "-v",
  "error",
  "-y",
  "-loop",
  "1",
  "-i",
  meeting,
  "-vf",
  "fps=1",
  "-t",
  "52",
  ...vp9,
  join(materials, "meeting.webm"),
]);
execFileSync("ffmpeg", [
  "-v",
  "error",
  "-y",
  "-f",
  "lavfi",
  "-i",
  "anullsrc=r=8000:cl=mono",
  "-t",
  "52",
  "-b:a",
  "8k",
  "-bitexact",
  join(materials, "meeting.mp3"),
]);
await rm(temp, { recursive: true });
