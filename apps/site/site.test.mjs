import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import { join, relative, sep } from "node:path";
import { after, before, test } from "node:test";
import axe from "axe-core";
import { chromium } from "playwright";
import { platforms } from "./content.mjs";

const base = "https://yuankai619.github.io/marginalia/";
const repo = "https://github.com/Yuankai619/marginalia";
const dist = join(import.meta.dirname, "dist");
const files = new Map();
for (const entry of readdirSync(dist, {
  recursive: true,
  withFileTypes: true,
})) {
  if (!entry.isFile()) continue;
  const path = join(entry.parentPath, entry.name);
  const url = base + relative(dist, path).split(sep).join("/");
  files.set(url.replace(/\/index\.html$/, "/"), path);
}

const archives = {
  Linux: "marginalia-desktop-linux-x86_64.tar.gz",
  macOS: "marginalia-desktop-macos-aarch64.zip",
  Windows: "marginalia-desktop-windows-x86_64.zip",
};
const downloads = platforms.map(
  ({ name }) =>
    `${repo}/releases/download/desktop-v0.1.0-preview.1/${archives[name]}`,
);

const readme = readFileSync(
  new URL("../../README.md", import.meta.url),
  "utf8",
);
const headings = [...readme.matchAll(/^## (.+)$/gm)].map(
  ([, title]) => `#${title.toLowerCase().replaceAll(" ", "-")}`,
);
const license = readFileSync(new URL("../../LICENSE", import.meta.url), "utf8");

async function checkLinks(page) {
  const links = await page.evaluate(() => {
    const attributes = ["href", "src", "srcset", "content"];
    const elements = document.querySelectorAll(
      '[href], [src], [srcset], [property="og:url"], [property="og:image"], [name="twitter:image"]',
    );
    return Array.from(elements, (element) => {
      const attr = attributes.find((key) => element.hasAttribute(key));
      return new URL(element.getAttribute(attr), location.href).href;
    });
  });
  for (const link of new Set(links)) {
    const { hash } = new URL(link);
    const url = link.split("#")[0];
    if (downloads.includes(link)) continue;
    if (url === repo) {
      assert.ok(
        !hash || headings.includes(hash),
        `Unknown README section: ${link}`,
      );
    } else if (url === `${repo}/blob/main/LICENSE`) {
      assert.ok(license.length && !hash, link);
    } else {
      assert.ok(
        files.has(url),
        `Missing local target or unexpected URL: ${link}`,
      );
      if (hash) {
        assert.equal(url, page.url());
        assert.ok(
          await page.evaluate(
            (id) => !!document.getElementById(id),
            hash.slice(1),
          ),
          link,
        );
      }
    }
  }
}

async function checkAccessibility(page) {
  await page.evaluate(axe.source);
  const issues = await page.evaluate(async () => {
    const { violations } = await window.axe.run(document, {
      runOnly: [
        "wcag2a",
        "wcag2aa",
        "wcag21a",
        "wcag21aa",
        "wcag22aa",
        "best-practice",
      ],
    });
    return violations.map(({ id, nodes }) => [
      id,
      nodes.map((node) => node.target),
    ]);
  });
  assert.deepEqual(issues, []);
}

let browser;
before(async () => {
  browser = await chromium.launch();
});
after(() => browser?.close());

async function localPage(t, options) {
  const page = await browser.newPage(options);
  const errors = [];
  t.after(async () => {
    await page.close();
    assert.deepEqual(errors, []);
  });
  page.on("pageerror", (error) => errors.push(error.message));
  // Intercept every request at the production URL. There is no root fallback or network access.
  await page.route("**/*", (route) => {
    const url = route.request().url();
    if (files.has(url)) return route.fulfill({ path: files.get(url) });
    errors.push(`Unexpected resource: ${url}`);
    return route.abort();
  });
  return page;
}

async function checkScreenshot(page, file) {
  const link = page.locator(".zoom:visible");
  const image = link.locator("img");
  await image.scrollIntoViewIfNeeded();
  await image.evaluate((node) => node.decode());
  const src = await image.evaluate((node) => node.currentSrc);
  assert.equal(src, `${base}assets/${file}.webp`);
  assert.equal(await link.getAttribute("href"), new URL(src).pathname);
}

test("the saved theme and matching screenshot apply before the deferred script", async (t) => {
  const page = await localPage(t, { colorScheme: "light" });
  await page.goto(base);
  await page.locator(".theme").click();
  await checkScreenshot(page, "reader-dark");
  const images = [];
  page.on("request", (request) => {
    if (request.url().endsWith(".webp")) images.push(request.url());
  });
  const script = Promise.withResolvers();
  await page.route("**/site.js", async (route) => {
    await script.promise;
    await route.fallback();
  });
  try {
    const en = await page.locator('nav a[lang="en"]').getAttribute("href");
    await page.goto(new URL(en, base).href, { waitUntil: "commit" });
    await page.waitForFunction(
      () =>
        document.readyState === "interactive" &&
        document.styleSheets.length > 0,
    );
    await checkScreenshot(page, "reader-dark");
    assert.ok(await page.locator(".theme").isHidden());
    assert.equal(
      await page
        .locator("html")
        .evaluate((node) => getComputedStyle(node).colorScheme),
      "dark",
    );
    assert.deepEqual(images, [`${base}assets/reader-dark.webp`]);
  } finally {
    script.resolve();
  }
  await page.waitForLoadState();
  await page.setViewportSize({ width: 375, height: 667 });
  await checkScreenshot(page, "reader-dark-mobile");
  await page.locator(".theme").click();
  await checkScreenshot(page, "reader-mobile");
});

test("screenshots and their links follow the system theme without scripts", async (t) => {
  const page = await localPage(t, {
    colorScheme: "dark",
    javaScriptEnabled: false,
    viewport: { width: 390, height: 844 },
  });
  await page.goto(base);
  await checkScreenshot(page, "reader-dark-mobile");
  await page.locator('label[for="editor"]').click();
  await checkScreenshot(page, "editor-dark-mobile");
  await page.emulateMedia({ colorScheme: "light" });
  await checkScreenshot(page, "editor-mobile");
});

for (const [lang, path] of [
  ["zh-TW", ""],
  ["en", "en/"],
]) {
  for (const [width, height, colorScheme] of [
    [1440, 900, "light"],
    [1024, 768, "dark"],
    [844, 390, "light"],
    [390, 844, "dark"],
    [375, 667, "dark"],
    [320, 568, "light"],
  ]) {
    test(`${lang} at ${width}px in ${colorScheme} mode`, async (t) => {
      const page = await localPage(t, {
        colorScheme,
        viewport: { width, height },
      });
      await page.goto(base + path);
      await page.evaluate(() => document.fonts.ready);
      assert.equal(await page.locator("html").getAttribute("lang"), lang);
      assert.equal(
        await page.locator('link[rel="canonical"]').getAttribute("href"),
        page.url(),
      );
      assert.equal(
        await page.locator('meta[property="og:title"]').getAttribute("content"),
        await page.title(),
      );
      const preview = await page
        .locator('meta[property="og:image"]')
        .getAttribute("content");
      assert.equal(preview, `${base}assets/share-${lang}.jpg`);
      assert.deepEqual(
        await page.evaluate(async (src) => {
          const image = new Image();
          image.src = src;
          await image.decode();
          return [image.naturalWidth, image.naturalHeight];
        }, preview),
        [1200, 630],
      );
      await checkLinks(page);
      assert.deepEqual(
        await page
          .locator("#download a")
          .evaluateAll((links) => links.map((link) => link.href)),
        downloads,
      );
      await checkAccessibility(page);

      const dark = colorScheme === "dark";
      const theme = page
        .getByRole("navigation")
        .getByRole("button", { pressed: dark });
      await theme.press("Space");
      assert.equal(
        await page.locator("html").getAttribute("data-theme"),
        dark ? "light" : "dark",
      );
      await page.keyboard.press("Space");
      await page.locator('.intro a[href="#download"]').focus();
      await page.keyboard.press("Tab");
      for (const id of ["reader", "replay", "editor"]) {
        if (id !== "reader") await page.keyboard.press("ArrowRight");
        assert.equal(
          await page.locator("input:checked:focus").getAttribute("id"),
          id,
        );
        const file =
          id + (dark ? "-dark" : "") + (width <= 640 ? "-mobile" : "");
        await checkScreenshot(page, file);
        assert.equal(
          await page.evaluate(() => document.documentElement.scrollWidth),
          width,
        );
      }
      const previewWidth = await page
        .locator(".zoom:visible img")
        .evaluate((node) => node.width);
      await page.keyboard.press("Tab");
      await page.keyboard.press("Enter");
      assert.ok(await page.getByRole("dialog").isVisible());
      assert.ok(await page.locator("dialog button:focus").isVisible());
      const enlarged = page.locator("dialog img");
      await enlarged.evaluate((node) => node.decode());
      if (width === 375) await checkAccessibility(page);
      assert.ok((await enlarged.evaluate((node) => node.width)) > previewWidth);
      if (width <= 844) {
        await page.keyboard.press("Tab");
        assert.ok(await page.locator(".pan:focus").isVisible());
        await page.keyboard.press("ArrowRight");
        await page.keyboard.press("ArrowDown");
        await page.waitForFunction(
          () => {
            const pan = document.querySelector(".pan");
            return pan.scrollLeft > 0 && pan.scrollTop > 0;
          },
          null,
          { timeout: 5000 },
        );
      }
      await page.keyboard.press(width <= 844 || dark ? "Escape" : "Enter");
      assert.ok(await page.locator(".zoom:focus").isVisible());
      await page.evaluate(() => {
        Object.defineProperty(navigator, "clipboard", {
          value: {
            writeText: async (text) => {
              window.copied = text;
            },
          },
        });
      });
      await page.locator(".copy").press("Enter");
      assert.equal(
        await page.evaluate(() => window.copied),
        [
          `git clone ${repo}.git`,
          "cd marginalia",
          "pnpm install",
          "(cd server && uv sync)",
          "pnpm dev",
        ].join("\n"),
      );
    });
  }
}
