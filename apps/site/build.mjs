import { readFileSync } from "node:fs";
import { copyFile, mkdir, readFile, rm, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { build } from "vite";
import { en, platforms, zh } from "./content.mjs";

const base = "/marginalia/";
const url = `https://yuankai619.github.io${base}`;
const project = "Yuankai619/marginalia";
const repo = `https://github.com/${project}`;
const out = join(import.meta.dirname, "dist");
const readme = await readFile(
  new URL("../../README.md", import.meta.url),
  "utf8",
);

// Catch renamed README sections in the regular pre-push build, without Chromium.
function section(title) {
  if (!readme.split(/\r?\n/).includes(`## ${title}`)) {
    throw new Error(`Missing README section: ${title}`);
  }
  return `${repo}#${title.toLowerCase().replaceAll(" ", "-")}`;
}

function head(page, other) {
  const image = `${url}assets/share-${page.lang}.jpg`;
  const canonical = url + page.path;
  return `<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width, initial-scale=1">
  <meta name="color-scheme" content="light dark">
  <meta http-equiv="Content-Security-Policy" content="default-src 'self'; base-uri 'none'; object-src 'none'; form-action 'none'; connect-src 'none'">
  <title>${page.title}</title>
  <meta name="description" content="${page.description}">
  <link rel="canonical" href="${canonical}">
  <link rel="alternate" hreflang="${zh.lang}" href="${url}">
  <link rel="alternate" hreflang="${en.lang}" href="${url}${en.path}">
  <link rel="alternate" hreflang="x-default" href="${url}">
  <meta property="og:type" content="website">
  <meta property="og:site_name" content="Marginalia">
  <meta property="og:locale" content="${page.locale}">
  <meta property="og:locale:alternate" content="${other.locale}">
  <meta property="og:url" content="${canonical}">
  <meta property="og:title" content="${page.title}">
  <meta property="og:description" content="${page.description}">
  <meta property="og:image" content="${image}">
  <meta property="og:image:width" content="1200">
  <meta property="og:image:height" content="630">
  <meta property="og:image:alt" content="${page.demo.poster}">
  <meta name="twitter:card" content="summary_large_image">
  <meta name="twitter:title" content="${page.title}">
  <meta name="twitter:description" content="${page.description}">
  <meta name="twitter:image" content="${image}">
  <meta name="twitter:image:alt" content="${page.demo.poster}">
  <link rel="icon" href="${base}assets/mark.svg">
  <script src="${base}assets/theme.js"></script>
  <link rel="stylesheet" href="${base}assets/site.css">
  <script src="${base}assets/site.js" defer></script>
</head>`;
}

/** Width and height, from the start of a lossy WebP file. */
function size(id) {
  const start = readFileSync(join(import.meta.dirname, `assets/${id}.webp`));
  return [26, 28].map((at) => start.readUInt16LE(at) & 0x3fff);
}
/** A picture in both themes. Hidden ones are lazy, so only the one on show is downloaded. */
const themed = (id, alt, attributes = "") => {
  const [width, height] = size(id);
  return ["", "-dark"]
    .map(
      (theme) =>
        `<img class="${theme ? "dark" : "light"}" src="${base}assets/${id}${theme}.webp" width="${width}" height="${height}" alt="${alt}" loading="lazy" ${attributes}>`,
    )
    .join("");
};

const icon = (path) =>
  `<svg viewBox="0 0 20 20" aria-hidden="true"><path d="${path}"/></svg>`;
const external = icon("M5 15 15 5M5 5H15V15");
const arrow = icon("M10 3V17M4 11L10 17L16 11");
const pause = icon("M7 4V16M13 4V16");
const play = icon("M6 3.5V16.5L16.5 10Z");
const again = icon("M4 4V8.5H8.5M4.4 8.5A6.5 6.5 0 1 1 3.8 12");

const buttons = (kind, items = {}) =>
  Object.entries(items)
    .map(
      ([id, text]) =>
        `<button type="button" class="chip" data-${kind}="${id}">${text}</button>`,
    )
    .join("");

function demo(page) {
  const { tabs, ...text } = page.demo;
  const ids = Object.keys(tabs);
  const script = JSON.stringify({
    ...text,
    try: Object.fromEntries(ids.map((id) => [id, tabs[id].try])),
  }).replaceAll("<", "\\u003c");
  return `<section class="demo" id="demo" aria-label="${text.label}">
      <div class="tabs" role="tablist" aria-label="${text.label}">
        ${ids
          .map(
            (id, i) =>
              `<button type="button" role="tab" id="tab-${id}" data-tab="${id}" aria-controls="stage" aria-selected="${!i}" ${i ? 'tabindex="-1"' : ""}><span>${tabs[id].name}</span></button>`,
          )
          .join("\n        ")}
      </div>
      <div id="stage" role="tabpanel" aria-labelledby="tab-${ids[0]}" tabindex="-1">
        <div class="guide">
          <p class="caption">${tabs[ids[0]].try}</p>
          <p class="tag">${text.tag}</p>
          <div class="controls">
            <button type="button" class="play" aria-label="${text.play}" title="${text.play}">${play}${pause}</button>
            <button type="button" class="reset" title="${text.reset}" aria-label="${text.reset}">${again}</button>
          </div>
          ${ids
            .map(
              (id, i) =>
                `<div class="chips" data-for="${id}" ${i ? "hidden" : ""}>${buttons("ask", tabs[id].ask)}${buttons("help", tabs[id].help)}${buttons("scene", tabs[id].more)}</div>`,
            )
            .join("\n          ")}
        </div>
        <div class="screen">
          <div class="poster">${themed("poster", text.poster, 'fetchpriority="high"')}${themed("poster-mobile", text.poster, 'fetchpriority="high"')}</div>
          <div class="failed" role="alert" hidden><p>${text.failed}</p><button type="button" class="chip">${text.retry}</button></div>
        </div>
      </div>
      <p class="note">${text.note}</p>
      <a href="#start">${text.next} ${arrow}</a>
      <script type="application/json" id="demo-text">${script}</script>
    </section>`;
}

function render(page, other) {
  const github = `<a href="${repo}">GitHub ${external}</a>`;
  return `<!doctype html>
<html lang="${page.lang}">
${head(page, other)}
<body id="top">
  <a class="skip" href="#main">${page.skip}</a>
  <header class="wrap">
    <a class="brand" href="${base}${page.path}">
      <img src="${base}assets/mark.svg" alt="" width="30" height="30">Marginalia
    </a>
    <nav>
      ${github}
      <a href="${base}${other.path}" lang="${other.lang}" hreflang="${other.lang}">${other.name}</a>
      <button class="theme" type="button" aria-label="${page.theme}" aria-pressed="false" hidden>
        <svg class="moon" viewBox="0 0 20 20" aria-hidden="true"><path d="M17.5 12A7.8 7.8 0 0 1 8 2.5 7.8 7.8 0 1 0 17.5 12Z"/></svg>
        <svg class="sun" viewBox="0 0 20 20" aria-hidden="true"><circle cx="10" cy="10" r="4"/><path d="M10 1V3M10 17V19M1 10H3M17 10H19M3.6 3.6L5 5M15 15L16.4 16.4M16.4 3.6L15 5M5 15L3.6 16.4"/></svg>
      </button>
      <a class="start" href="#start">${page.start} ${arrow}</a>
    </nav>
  </header>
  <main class="wrap" id="main">
    <div class="intro">
      <h1>${page.headline}</h1>
      <div>
        <p>${page.intro}</p>
        <a class="start" href="#download">${page.download} ${arrow}</a>
        <a href="#install">${page.source}</a>
      </div>
    </div>
    ${demo(page)}
    <section class="cases" id="cases">
      <h2>${page.casesTitle}</h2>
      ${page.cases
        .map(
          ({ scene, title, text, alt }) => `<article>
        <div>
          <h3>${title}</h3>
          <p>${text}</p>
          <button type="button" class="open" data-scene="${scene}" aria-label="${page.try}: ${title}">${page.try}</button>
        </div>
        ${themed(`case-${scene}`, alt)}
      </article>`,
        )
        .join("\n      ")}
    </section>
    <section class="voice" id="recording">
      <h2>${page.voice.title}</h2>
      <div>
        <dl>${page.voice.facts.map(([q, a]) => `<dt>${q}</dt><dd>${a}</dd>`).join("\n          ")}</dl>
        <p>${page.voice.limit}</p>
        <p class="tries">
          <button type="button" class="open" data-scene="voiceprint">${page.voice.try}</button>
          <button type="button" class="open" data-scene="library">${page.voice.library}</button>
        </p>
      </div>
      <figure>${themed("case-voiceprint", page.voice.alt)}</figure>
    </section>
    <section id="start">
      <h2>${page.before}</h2>
      <dl>${page.facts.map(([q, a]) => `<dt>${q}</dt><dd>${a}</dd>`).join("\n        ")}</dl>
    </section>
    <section id="download">
      <h2>${page.download}</h2>
      <div>
        <p>${page.preview}</p>
        <p>${page.updates}</p>
        <dl>${platforms
          .map((platform) => {
            const [requirements, instructions] = platform[page.lang];
            return `<dt><a class="start" href="${repo}/releases/download/desktop-v0.1.0-preview.1/${platform.file}">${platform.name} ${external}</a> ${requirements}</dt>
          <dd>${instructions}</dd>`;
          })
          .join("\n        ")}</dl>
        <p>${page.dependencies}</p>
        <p>${page.privacy}</p>
      </div>
    </section>
    <section id="install">
      <div>
        <h2>${page.install}</h2>
        <a href="${section("Requirements")}">${page.guide} ${external}</a>
      </div>
      <div>
        <p>${page.tools}</p>
        <div class="commands">
          <pre><code>git clone https://github.com/<wbr>${project}.git
cd marginalia
pnpm install
(cd server &amp;&amp; uv sync)
pnpm dev</code></pre>
          <button type="button" class="copy" data-copied="${page.copied}" data-selected="${page.selected}" aria-live="polite" hidden>${page.copy}</button>
        </div>
        <p>${page.first}</p>
      </div>
    </section>
  </main>
  <footer class="wrap">
    ${github}
    <a href="${repo}/blob/main/LICENSE">${page.license} ${external}</a>
    <a href="${section("Deploying a static reader")}">${page.share} ${external}</a>
    <a href="#top">${page.top} ${arrow}</a>
  </footer>
</body>
</html>
`;
}

// Only ship the landing pages, the demo and their own assets. Never run the course export here.
await rm(out, { recursive: true, force: true });
await mkdir(join(out, "assets"), { recursive: true });
await build({
  configFile: join(import.meta.dirname, "vite.config.mjs"),
  logLevel: "error",
});
const files = ["mark.svg", "site.css", "site.js", "theme.js"];
for (const [page, other] of [
  [zh, en],
  [en, zh],
]) {
  await mkdir(join(out, page.path), { recursive: true });
  await writeFile(join(out, page.path, "index.html"), render(page, other));
  files.push(`share-${page.lang}.jpg`);
}
const pictures = zh.cases.map(({ scene }) => `case-${scene}`);
for (const id of ["poster", "poster-mobile", "case-voiceprint", ...pictures])
  files.push(`${id}.webp`, `${id}-dark.webp`);
for (const file of files) {
  await copyFile(
    join(import.meta.dirname, "assets", file),
    join(out, "assets", file),
  );
}
const geist = "@fontsource-variable/geist/";
await copyFile(
  new URL(import.meta.resolve(`${geist}files/geist-latin-wght-normal.woff2`)),
  join(out, "assets/geist.woff2"),
);
await copyFile(
  new URL(import.meta.resolve(`${geist}LICENSE`)),
  join(out, "assets/geist-license.txt"),
);
