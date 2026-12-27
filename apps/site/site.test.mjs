import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import { join, relative, sep } from "node:path";
import { after, before, test } from "node:test";
import axe from "axe-core";
import { chromium } from "playwright";

const base = "https://yuankai619.github.io/marginalia/";
const repo = "https://github.com/Yuankai619/marginalia";
const dist = join(import.meta.dirname, "dist");
const files = new Map();
for (const entry of readdirSync(dist, { recursive: true, withFileTypes: true })) {
  if (!entry.isFile()) continue;
  const path = join(entry.parentPath, entry.name);
  const url = base + relative(dist, path).split(sep).join("/");
  files.set(url.replace(/\/index\.html$/, "/"), path);
}

// Validate the only outbound links against this checkout, including GitHub README anchors.
const readme = readFileSync(new URL("../../README.md", import.meta.url), "utf8");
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
    if (url === repo) {
      assert.ok(!hash || headings.includes(hash), `Unknown README section: ${link}`);
    } else if (url === `${repo}/blob/main/LICENSE`) {
      assert.ok(license.length && !hash, link);
    } else {
      assert.ok(files.has(url), `Missing local target or unexpected URL: ${link}`);
      if (hash) {
        assert.equal(url, page.url());
        assert.ok(await page.evaluate((id) => !!document.getElementById(id), hash.slice(1)), link);
      }
    }
  }
}

async function checkAccessibility(page) {
  await page.evaluate(axe.source);
  const issues = await page.evaluate(async () => {
    const { violations } = await window.axe.run(document, {
      runOnly: ["wcag2a", "wcag2aa", "wcag21a", "wcag21aa", "wcag22aa", "best-practice"],
    });
    return violations.map(({ id, nodes }) => [id, nodes.map((node) => node.target)]);
  });
  assert.deepEqual(issues, []);
}

let browser;
before(async () => {
  browser = await chromium.launch();
});
after(() => browser?.close());

for (const [lang, path] of [
  ["zh-TW", ""],
  ["en", "en/"],
]) {
  for (const [width, colorScheme] of [
    [1440, "light"],
    [1024, "dark"],
    [390, "dark"],
    [320, "light"],
  ]) {
    test(`${lang} at ${width}px in ${colorScheme} mode`, async (t) => {
      const page = await browser.newPage({ colorScheme, viewport: { width, height: 850 } });
      t.after(() => page.close());
      const errors = [];
      page.on("pageerror", (error) => errors.push(error.message));
      // Intercept every request at the production URL. There is no root fallback or network access.
      await page.route("**/*", (route) => {
        const url = route.request().url();
        if (files.has(url)) return route.fulfill({ path: files.get(url) });
        errors.push(`Unexpected resource: ${url}`);
        return route.abort();
      });
      await page.goto(base + path);
      await page.evaluate(() => document.fonts.ready);
      assert.equal(await page.locator("html").getAttribute("lang"), lang);
      assert.equal(await page.locator('link[rel="canonical"]').getAttribute("href"), page.url());
      assert.equal(
        await page.locator('meta[property="og:title"]').getAttribute("content"),
        await page.title(),
      );
      const preview = await page.locator('meta[property="og:image"]').getAttribute("content");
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
      await checkAccessibility(page);

      const dark = colorScheme === "dark";
      const theme = page.getByRole("navigation").getByRole("button", { pressed: dark });
      await theme.press("Space");
      assert.equal(await page.locator("html").getAttribute("data-theme"), dark ? "light" : "dark");
      await page.keyboard.press("Space");
      await page.locator(".start").focus();
      await page.keyboard.press("Tab");
      for (const id of ["reader", "replay", "editor"]) {
        if (id !== "reader") await page.keyboard.press("ArrowRight");
        assert.equal(await page.locator("input:checked:focus").getAttribute("id"), id);
        const image = page.locator("figure:visible img");
        const file = id + (dark ? "-dark" : "") + (width <= 640 ? "-mobile" : "");
        await page.waitForFunction(
          () => {
            const img = document.querySelector("input:checked + label + figure img");
            return img.complete && img.naturalWidth > 0;
          },
          null,
          { timeout: 5000 },
        );
        await image.evaluate((node) => node.decode());
        assert.equal(await image.evaluate((node) => node.currentSrc), `${base}assets/${file}.webp`);
        assert.equal(await page.evaluate(() => document.documentElement.scrollWidth), width);
      }
      await page.keyboard.press("Tab");
      await page.keyboard.press("Enter");
      assert.ok(await page.getByRole("dialog").isVisible());
      assert.ok(await page.locator("dialog button:focus").isVisible());
      await page.keyboard.press(dark ? "Escape" : "Enter");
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
      assert.deepEqual(errors, []);
    });
  }
}
