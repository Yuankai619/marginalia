import { copyFile, mkdir, readFile, rm, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { en, platforms, zh } from "./content.mjs";

const base = "/marginalia/";
const url = `https://yuankai619.github.io${base}`;
const project = "Yuankai619/marginalia";
const repo = `https://github.com/${project}`;
const out = join(import.meta.dirname, "dist");
const orbit = await readFile(new URL("./orbit.svg", import.meta.url), "utf8");
const variants = ["", "-dark", "-mobile", "-dark-mobile"];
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
  <meta property="og:image:alt" content="${page.views.reader.alt}">
  <meta name="twitter:card" content="summary_large_image">
  <meta name="twitter:title" content="${page.title}">
  <meta name="twitter:description" content="${page.description}">
  <meta name="twitter:image" content="${image}">
  <meta name="twitter:image:alt" content="${page.views.reader.alt}">
  <link rel="icon" href="${base}assets/mark.svg">
  <script src="${base}assets/theme.js"></script>
  <link rel="stylesheet" href="${base}assets/site.css">
  <script src="${base}assets/site.js" defer></script>
</head>`;
}

// Keep the image and its new-tab target together, even without JavaScript.
function screenshot(page, id, variant, first) {
  const src = `${base}assets/${id}${variant}.webp`;
  const dark = variant.includes("dark");
  const mobile = variant.includes("mobile");
  return `<a class="zoom ${dark ? "dark" : "light"} ${mobile ? "mobile" : "desktop"}" href="${src}">
          <img src="${src}" width="${mobile ? 390 : 1176}" height="${mobile ? 710 : 646}"
            alt="${page.views[id].alt}" loading="lazy" ${first ? 'fetchpriority="high"' : ""}>
          <span>
            <svg viewBox="0 0 20 20" aria-hidden="true"><path d="M3 8V3H8M12 3H17V8M17 12V17H12M8 17H3V12"/></svg>
            ${page.expand}
          </span>
        </a>`;
}

function view(page, id, index) {
  const { title, text } = page.views[id];
  return `<input class="sr-only" type="radio" name="view" id="${id}" ${index === 0 ? "checked" : ""}>
      <label for="${id}">
        <span class="index" aria-hidden="true">0${index + 1}</span>
        <strong>${title}</strong>
        <span class="summary">${text}</span>
      </label>
      <figure>
        <p class="detail">${text}</p>
        ${variants.map((variant) => screenshot(page, id, variant, index === 0)).join("\n        ")}
        <figcaption>${page.caption}</figcaption>
      </figure>`;
}

const external =
  '<svg viewBox="0 0 20 20" aria-hidden="true"><path d="M5 15 15 5M5 5H15V15"/></svg>';
const arrow =
  '<svg viewBox="0 0 20 20" aria-hidden="true"><path d="M10 3V17M4 11L10 17L16 11"/></svg>';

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
      <p>${page.intro}</p>
      <a class="start" href="#download">${page.download} ${arrow}</a>
      ${orbit}
    </div>
    <fieldset>
      <legend class="sr-only">${page.tour}</legend>
      <div class="tour">
        ${Object.keys(page.views)
          .map((id, i) => view(page, id, i))
          .join("\n        ")}
      </div>
    </fieldset>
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
  <dialog aria-label="${page.expand}">
    <form method="dialog"><button aria-label="${page.close}" autofocus>×</button></form>
    <div class="pan" tabindex="0"></div>
  </dialog>
</body>
</html>
`;
}

// Only ship the landing pages and their own assets. Never run the course export here.
await rm(out, { recursive: true, force: true });
await mkdir(join(out, "assets"), { recursive: true });
const files = ["mark.svg", "site.css", "site.js", "theme.js"];
for (const [page, other] of [
  [zh, en],
  [en, zh],
]) {
  await mkdir(join(out, page.path), { recursive: true });
  await writeFile(join(out, page.path, "index.html"), render(page, other));
  files.push(`share-${page.lang}.jpg`);
}
for (const id of Object.keys(zh.views)) {
  for (const suffix of variants) {
    files.push(`${id}${suffix}.webp`);
  }
}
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
