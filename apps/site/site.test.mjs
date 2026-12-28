import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { after, before, describe, test } from "node:test";
import { gzipSync } from "node:zlib";
import axe from "axe-core";
import { chromium } from "playwright";
import { en, zh } from "./content.mjs";
import { base, serve, siteFiles } from "./media/serve.mjs";

const repo = "https://github.com/Yuankai619/marginalia";
const files = siteFiles();

const archives = {
  Linux: "marginalia-desktop-linux-x86_64.tar.gz",
  macOS: "marginalia-desktop-macos-aarch64.zip",
  Windows: "marginalia-desktop-windows-x86_64.zip",
};
const downloads = Object.values(archives).map(
  (file) => `${repo}/releases/latest/download/${file}`,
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
    const url = link.split(/[?#]/)[0];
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
      // The demo is checked on its own, below.
      iframes: false,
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
  page.setDefaultTimeout(12_000);
  const errors = [];
  t.after(async () => {
    await page.close();
    assert.deepEqual(errors, []);
  });
  page.on("pageerror", (error) => {
    if (!page.allowed?.test(error.message)) errors.push(error.message);
  });
  page.on("console", (message) => {
    if (message.type() === "error" && !page.allowed?.test(message.text()))
      errors.push(message.text());
  });
  // Every request is answered at the production URL. There is no root fallback or network access.
  await serve(page, files, (url) => errors.push(`Unexpected resource: ${url}`));
  // Asking for the microphone or the screen is an error too.
  await page.addInitScript(() => {
    if (navigator.mediaDevices)
      for (const name of ["getUserMedia", "getDisplayMedia"])
        navigator.mediaDevices[name] = () =>
          console.error(`The page called ${name}`);
  });
  return page;
}

const up = "iframe[data-ready]";
/** The landing page with the demo up, and the demo's frame. Without a tour unless asked for one. */
async function withDemo(t, { path = "", tour = false, ...options } = {}) {
  const page = await localPage(t, {
    reducedMotion: tour ? "no-preference" : "reduce",
    viewport: { width: 1440, height: 900 },
    ...options,
  });
  await page.goto(base + path);
  await page.locator(up).waitFor();
  // A tour goes on until the visitor presses something. Here that is an empty spot in the app's bar.
  if (!tour) {
    await page.locator(".cover").click({ position: { x: 200, y: 6 } });
    await intoView(page);
  }
  return { page, demo: page.frameLocator(up) };
}
/** All of the demo's window: its fixed bars cannot be scrolled to from in there. */
const intoView = (page) =>
  page.locator(".screen").evaluate((node) => node.scrollIntoView());
const showing = (locator) => locator.first().waitFor({ timeout: 10_000 });
/** The player in the demo is running, with these words of the teacher as its caption. */
const said = (page, words) =>
  page.waitForFunction(
    ([frame, words]) => {
      const video = document
        .querySelector(frame)
        ?.contentDocument.querySelector("video");
      return [...(video?.textTracks[0]?.activeCues ?? [])].some((cue) =>
        cue.text.includes(words),
      );
    },
    [up, words],
  );
/** Nothing of the visitor's stays in the browser. */
const stored = async (page) =>
  assert.deepEqual(
    await page.evaluate(() => [
      Object.keys(localStorage),
      Object.keys(sessionStorage),
      document.cookie,
    ]),
    [[], [], ""],
  );
const caption = (page, words) =>
  page.locator(".caption", { hasText: words }).waitFor({ timeout: 30_000 });
const selected = (page) =>
  page.locator('[role="tab"][aria-selected="true"]').getAttribute("data-tab");
const tab = (page, name) => page.getByRole("tab", { name, exact: true });
const button = (within, name) =>
  within.getByRole("button", { name, exact: true });

const desktop = { width: 1440, height: 900 };
const phone = { width: 360, height: 740 };

describe("the page", { concurrency: 6, timeout: 70_000 }, () => {
  test("a saved theme and its picture apply before the deferred script", async (t) => {
    const page = await localPage(t, {
      colorScheme: "light",
      reducedMotion: "reduce",
    });
    await page.goto(base);
    await page.locator(".theme").click();
    await page.route("**/site.js", () => {}); // never arrives
    await page.goto(`${base}en/`, { waitUntil: "commit" });
    await page.waitForFunction(() => document.styleSheets.length > 0);
    const poster = page.locator(".poster img:visible");
    await poster.waitFor();
    assert.equal(
      await poster.evaluate((node) =>
        node.decode().then(() => node.currentSrc),
      ),
      `${base}assets/poster-dark.webp`,
    );
    assert.equal(
      await page
        .locator("html")
        .evaluate((node) => getComputedStyle(node).colorScheme),
      "dark",
    );
  });

  test("without scripts the words, pictures and downloads are there", async (t) => {
    const page = await localPage(t, {
      colorScheme: "dark",
      javaScriptEnabled: false,
      viewport: phone,
    });
    await page.goto(base);
    assert.match(
      await page.locator(".poster img:visible").getAttribute("src"),
      /poster-mobile-dark\.webp$/,
    );
    for (const { title } of zh.cases)
      assert.ok(await page.getByRole("heading", { name: title }).isVisible());
    assert.ok(await page.locator("#download dt a").first().isVisible());
    assert.equal(await page.locator("button:visible").count(), 0);
  });

  test("both languages describe update notifications without tying downloads to a build", async (t) => {
    const page = await localPage(t, { javaScriptEnabled: false });
    for (const { lang, path } of [zh, en]) {
      await page.goto(base + path);
      const copy = await page.locator("#download").textContent();
      assert.doesNotMatch(copy, /\d+\.\d+\.\d+|\d+\s*MB/);
      assert.match(
        copy,
        lang === "zh-TW"
          ? /提醒你.*決定是否更新/
          : /let you know.*decide whether to update/i,
      );
    }
  });

  test("the first load stays small", async (t) => {
    const page = await localPage(t, { viewport: desktop });
    const scripts = new Set();
    page.on("request", (request) => {
      if (request.resourceType() === "script") scripts.add(request.url());
    });
    await page.goto(base);
    await page.locator(up).waitFor();
    await page.waitForTimeout(1500);
    const size = [...scripts].reduce(
      (sum, url) => sum + gzipSync(readFileSync(files.get(url))).length,
      0,
    );
    t.diagnostic(`${scripts.size} scripts, ${Math.round(size / 1024)} KB gzip`);
    // 150 KB is the aim. The app's own code is part of it, so there is room for changes made over there.
    assert.ok(size <= 200 * 1024, `${size} bytes`);
  });

  test("no caption of a tour moves the demo", async (t) => {
    for (const { path } of [zh, en])
      for (const width of [360, 390, 768, 1440]) {
        const page = await localPage(t, {
          reducedMotion: "reduce",
          viewport: { width, height: 800 },
        });
        await page.goto(base + path);
        const heights = await page.evaluate(() => {
          const { steps } = JSON.parse(
            document.querySelector("#demo-text").textContent,
          );
          const node = document.querySelector(".caption");
          return Object.values(steps).map((words) => {
            node.textContent = words;
            return document.querySelector(".guide").offsetHeight;
          });
        });
        assert.equal(new Set(heights).size, 1, `${path} ${width}: ${heights}`);
      }
  });

  for (const page_ of [zh, en]) {
    const { lang, path } = page_;
    for (const [width, height, colorScheme] of [
      [1440, 900, "light"],
      [1366, 768, "dark"],
      [1024, 768, "dark"],
      [844, 390, "light"],
      [390, 844, "dark"],
      [375, 667, "dark"],
      [320, 568, "light"],
    ]) {
      test(`${lang} at ${width}px in ${colorScheme} mode`, async (t) => {
        const page = await localPage(t, {
          colorScheme,
          reducedMotion: "reduce",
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
          await page
            .locator('meta[property="og:title"]')
            .getAttribute("content"),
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
        // The demo is on the first screen, and nothing moves when it takes the picture's place.
        const top = () =>
          page.locator(".screen").evaluate((node) => node.offsetTop);
        const before = await top();
        if (height > 700) assert.ok(before < height * 0.8, `${before}`);
        await page.locator(up).waitFor();
        assert.equal(await top(), before);
        if (width > 1100) {
          const first = page
            .frameLocator(up)
            .locator("button.timestamp", { hasText: "02:16" });
          const { y, height: tall } = await first.boundingBox();
          assert.ok(y + tall < height, `${y}`);
        }
        await checkAccessibility(page);
        for (const id of ["read", "record", "tutor", "exam"]) {
          await page.locator(`#tab-${id}`).click();
          assert.equal(
            await page.evaluate(() => document.documentElement.scrollWidth),
            width,
          );
        }

        const dark = colorScheme === "dark";
        const theme = page
          .getByRole("navigation")
          .getByRole("button", { pressed: dark });
        await theme.press("Space");
        assert.equal(
          await page.locator("html").getAttribute("data-theme"),
          dark ? "light" : "dark",
        );
        // The demo follows.
        await page
          .frameLocator(up)
          .locator(dark ? "html:not(.dark)" : "html.dark")
          .waitFor();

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
});

describe("the demo by hand", { concurrency: 6, timeout: 70_000 }, () => {
  for (const [device, viewport] of Object.entries({ desktop, phone })) {
    test(`reading and editing, ${device}`, async (t) => {
      const { page, demo } = await withDemo(t, { viewport });
      await demo.locator("button.timestamp", { hasText: "02:16" }).click();
      await said(page, "手電筒");
      await demo.getByRole("tab", { name: /逐字稿/ }).click();
      await showing(demo.locator("li[data-demo-now]", { hasText: "手電筒" }));
      await button(demo, "下一頁").click();
      await showing(demo.getByRole("heading", { name: "上弦與下弦" }));

      await demo.getByRole("tab", { name: "筆記", exact: true }).click();
      await button(demo, "編輯").click();
      const editor = demo.locator(".cm-content");
      await editor.waitFor({ timeout: 15_000 });
      await editor.click();
      await page.keyboard.press("ControlOrMeta+Home");
      // Asking the site for this picture would tell it what was typed. `localPage` fails on any such request.
      await page.keyboard.type(
        "自己補的。![觀測插圖](assets/astro-note.png)\n\n",
      );
      await button(demo, "儲存").click();
      await button(demo, "完成").click();
      await editor.waitFor({ state: "detached" });
      await showing(demo.getByText("［圖：觀測插圖］"));
      await stored(page);
      await button(page, zh.demo.reset).click();
      await showing(demo.getByRole("heading", { name: "用一顆球想像月相" }));
      await button(demo, "下一頁").click();
      await showing(demo.getByRole("heading", { name: "上弦與下弦" }));
      assert.equal(await demo.getByText("自己補的。").count(), 0);
      await stored(page);
      await page.goto(`${base}en/`);
      await stored(page);
    });

    test(`recording a meeting, ${device}`, async (t) => {
      const { page, demo } = await withDemo(t, { viewport });
      await tab(page, zh.demo.tabs.record.name).click();
      await button(page, zh.demo.tabs.record.more.meeting).click();
      await showing(button(demo, "開始錄製"));
      // One course, so nothing to choose.
      assert.ok(await demo.getByLabel("存入課程").isHidden());
      await demo.getByLabel("錄製名稱").fill("研究所討論");
      await button(demo, "開始錄製").click();
      await button(demo, "停止並儲存").click();
      await demo
        .getByRole("heading", { name: "逐字稿" })
        .waitFor({ timeout: 15_000 });
      assert.match(
        await demo.locator("video").getAttribute("src"),
        /meeting\.webm$/,
      );
      await demo.getByRole("link", { name: "前往課程" }).click();
      await button(demo, "播放「研究所討論」").click();
      const video = demo.locator("video");
      await video.waitFor();
      assert.match(
        await video.evaluate((node) => node.currentSrc),
        /meeting\.webm$/,
      );
    });

    test(`recording twice, ${device}`, async (t) => {
      const { page, demo } = await withDemo(t, { viewport });
      await tab(page, zh.demo.tabs.record.name).click();
      const record = async () => {
        await button(demo, "測試麥克風").click();
        await showing(demo.getByText("收到聲音", { exact: true }));
        await button(demo, "開始錄製").click();
        await showing(demo.getByText(/^0?0:0[12]$/));
        await button(demo, "停止並儲存").click();
        await demo
          .getByRole("heading", { name: "逐字稿" })
          .waitFor({ timeout: 15_000 });
      };
      await record();
      await button(demo, "編輯說話者 1").click();
      const dialog = demo.getByRole("dialog");
      assert.equal(await dialog.getByRole("checkbox").isChecked(), false);
      await dialog.getByLabel("姓名").fill("林老師");
      await dialog.getByRole("checkbox").check();
      await button(dialog, "儲存").click();
      await dialog.waitFor({ state: "detached" });
      await showing(
        demo.locator("li", { hasText: "林老師" }).filter({ visible: true }),
      );
      assert.equal(
        await demo.getByText("說話者 1", { exact: true }).count(),
        0,
      );
      const said = demo.getByText("今天請大家把觀測計畫講一遍。安安先開始。");
      await showing(said);
      await demo.locator("select").selectOption({ label: "說話者 2" });
      await said.waitFor({ state: "detached" });
      await demo
        .locator("header")
        .getByRole("link", { name: /錄製/ })
        .first()
        .click();
      await record();
      await showing(demo.getByText("聲紋自動辨識"));
      await showing(
        demo.locator("li", { hasText: "林老師" }).filter({ visible: true }),
      );
    });

    test(`asking the tutor, ${device}`, async (t) => {
      const { page, demo } = await withDemo(t, { viewport });
      await tab(page, zh.demo.tabs.tutor.name).click();
      const cited = {
        shadow: ["02:16", "手電筒"],
        quarter: ["03:16", "更好用的是時間"],
        eclipse: ["04:20", "所以月食一定在滿月"],
      };
      const questions = Object.entries(zh.demo.tabs.tutor.ask);
      for (const [i, [id, question]] of questions.entries()) {
        // The last one from a window that has become narrow meanwhile.
        if (i === 2) await page.setViewportSize(phone);
        await button(page, question).click();
        await showing(demo.locator("[role=log]", { hasText: question }));
        await demo
          .getByText(/^完成，/)
          .nth(i)
          .waitFor({ timeout: 25_000 });
        // On a phone this leaves the conversation for the page with the player.
        const [time, words] = cited[id];
        await demo
          .locator("[role=log] button.timestamp", { hasText: time })
          .last()
          .click();
        await said(page, words);
      }
    });

    test(`a mock exam, ${device}`, async (t) => {
      const { page, demo } = await withDemo(t, { viewport });
      const { sample, quiz, handout, ...help } = zh.demo.tabs.exam.help;
      const offered = (...names) =>
        page.waitForFunction(
          (names) =>
            String(names) ===
            String(
              [...document.querySelectorAll(".chips:not([hidden]) .chip")]
                .filter((node) => !node.hidden)
                .map((node) => node.textContent),
            ),
          names,
        );
      await tab(page, zh.demo.tabs.exam.name).click();
      await demo.locator("label", { hasText: "下弦月" }).click();
      await button(page, sample).click();
      const answer = demo.getByLabel("第 2 題的答案");
      await demo.getByText("已作答 2 / 2").waitFor();
      const text = await answer.inputValue();
      assert.match(text, /反射太陽光/);
      // Away from the paper there is nothing to fill in, and the answers wait.
      for (const away of [handout, help["page-4"]]) {
        await offered(sample, help["page-4"], handout);
        await button(page, away).click();
        await offered(quiz);
        assert.equal(await demo.getByRole("link", { name: "準備" }).count(), 0);
        await button(page, quiz).click();
        await answer.waitFor();
        assert.equal(await answer.inputValue(), text);
        assert.ok(await demo.getByLabel("下弦月").isChecked());
      }
      await intoView(page);
      await button(demo, "交卷並對答案").click();
      await showing(demo.getByText("正確答案", { exact: true }));
      await offered(help["page-4"], handout);
      // The prepared verdict is for the sample. Other answers get the rubric and no score.
      await button(demo, "請 AI 批改").click();
      await showing(demo.getByText("沒寫到的要點"));
      await showing(demo.getByText("4 / 6"));
      await demo
        .locator("textarea")
        .last()
        .fill("月相和地球的影子無關。月球反射一半的太陽光，繞著地球走。");
      await button(demo, "再批改一次").click();
      await showing(demo.getByText(/示範沒有呼叫模型，所以沒有替你的答案評分/));
      assert.equal(await demo.getByText("6 / 6").count(), 0);
      assert.equal(await demo.getByText("可能被扣分的地方").count(), 0);
      await stored(page);
    });

    test(`choosing what to export, ${device}`, async (t) => {
      const { page, demo } = await withDemo(t, { viewport });
      await page.locator('.open[data-scene="export"]').press("Enter");
      await demo.getByLabel(/你自己編輯過的筆記（1 頁）/).uncheck();
      await intoView(page);
      await button(demo, "開始匯出").click();
      const result = demo.getByLabel("通知");
      await showing(result.getByText("逐字稿（1 部錄影）"));
      await showing(result.getByText("不會公開：你編輯過的筆記（1 頁）"));
      await showing(result.getByText(/沒有產生 ZIP/));
    });

    test(`every use case opens its state, ${device}`, async (t) => {
      const { page, demo } = await withDemo(t, { viewport });
      const states = {
        handout: demo.getByRole("heading", { name: /月相：看見多少亮面/ }),
        replay: demo.locator("video"),
        record: button(demo, "測試麥克風"),
        meeting: button(demo, "開始錄製"),
        speakers: demo.getByText(/我可以從操場補拍/),
        slides: demo.getByText("本頁課堂未講解，以下根據投影片整理。"),
        export: demo.getByRole("dialog", { name: "匯出網站" }),
        voiceprint: demo.getByRole("dialog", { name: "編輯說話者" }),
        library: demo.getByRole("heading", { name: "聲紋庫" }),
      };
      const buttons = page.locator(".open");
      const scenes = await buttons.evaluateAll((all) =>
        all.map((node) => node.dataset.scene),
      );
      assert.deepEqual(scenes.toSorted(), Object.keys(states).toSorted());
      for (const [i, scene] of scenes.entries()) {
        await buttons.nth(i).press("Enter");
        await showing(states[scene]);
        await caption(page, zh.demo.scenes[scene] ?? zh.demo.tabs[scene]?.try);
        assert.ok(
          await page.locator("#stage").evaluate((node) => {
            const { top } = node.getBoundingClientRect();
            return document.activeElement === node && top >= 0 && top < 200;
          }),
          scene,
        );
      }
    });
  }

  test("everything can be reached and used with the keyboard", async (t) => {
    const { page, demo } = await withDemo(t);
    await page.locator('.intro a[href="#install"]').focus();
    await page.keyboard.press("Tab");
    assert.equal(
      await page.evaluate(() => document.activeElement.id),
      "tab-read",
    );
    for (const id of ["record", "tutor", "exam", "read", "record"]) {
      await page.keyboard.press("ArrowRight");
      assert.equal(await selected(page), id);
      assert.equal(
        await page.locator("#stage").getAttribute("aria-labelledby"),
        `tab-${id}`,
      );
    }
    await showing(button(demo, "測試麥克風"));
    // Play, start over, two shortcuts, then into the demo itself.
    for (let i = 0; i < 30; i++) {
      await page.keyboard.press("Tab");
      if (
        await button(demo, "測試麥克風").evaluate(
          (node) => node === document.activeElement,
        )
      )
        break;
    }
    await page.keyboard.press("Enter");
    await showing(button(demo, "開始錄製"));
    // And out again at the end.
    for (let i = 0; i < 30; i++) {
      await page.keyboard.press("Tab");
      if (await page.evaluate(() => document.activeElement.matches(".open")))
        return;
    }
    assert.fail("The focus never left the demo");
  });

  for (const [device, viewport] of Object.entries({ desktop, phone }))
    test(`only what works is there, ${device}`, async (t) => {
      const { page, demo } = await withDemo(t, { viewport });
      const names = (...roles) =>
        demo.locator("main").evaluate(
          (main, roles) =>
            [...document.querySelectorAll(roles.join())]
              .filter((node) => node.checkVisibility())
              .filter((node) => main.contains(node) || node.role)
              .map((node) => (node.ariaLabel ?? node.textContent).trim()),
          roles,
        );
      const home = ["課程的更多動作", "播放「第三堂課」", "列出每一段"];
      const course = async () => {
        await demo.getByText("錄影和投影片的對應").click();
        assert.deepEqual(
          await names("button:enabled", "input", "select"),
          home,
        );
        await button(demo, home[0]).click();
        assert.deepEqual(await names("[role=menuitem]"), ["匯出網站"]);
        await page.keyboard.press("Escape");
      };
      await page.locator('.open[data-scene="export"]').press("Enter");
      await showing(demo.getByRole("dialog", { name: "匯出網站" }));
      await intoView(page);
      await button(demo, "取消").click();
      await showing(demo.getByText(/安裝後，可以在這裡加入投影片和錄影/));
      await course();

      // The exam pages have English controls, which the list of exams takes over.
      await page.locator('.open[data-scene="handout"]').press("Enter");
      const contents = await names("button", "summary");
      assert.ok(!contents.some((name) => /編輯|新增/.test(name)), contents);
      await button(demo, "English").click();
      await showing(demo.getByRole("link", { name: "Handout" }));
      const english = await names("button", "summary");
      assert.ok(!english.some((name) => /Edit|Add/.test(name)), english);
      if (viewport === phone) await demo.locator("header a").nth(1).click();
      else await demo.getByRole("link", { name: "天文學入門" }).click();
      await showing(demo.getByRole("heading", { name: "Exam prep" }));
      await course();

      // The label of a note and the tab for its checks agree.
      await tab(page, zh.demo.tabs.read.name).click();
      await demo.getByRole("tab", { name: "筆記檢查" }).click();
      await showing(demo.getByText("這頁還沒檢查過"));
      assert.ok(await demo.getByText("AI 初稿", { exact: true }).isVisible());
      assert.equal(await button(demo, "檢查這頁筆記").count(), 0);
      assert.equal(await button(demo, "這頁筆記的更多動作").count(), 0);
      await button(demo, "編輯").click();
      await demo.locator(".cm-content").waitFor({ timeout: 15_000 });
      assert.equal(await button(demo, "插入圖片").count(), 0);
    });

  test("a demo that does not arrive can be loaded again", async (t) => {
    const page = await localPage(t, {
      reducedMotion: "reduce",
      viewport: desktop,
    });
    page.allowed = /Failed to (load|fetch)|preload|error loading/i;
    await page.clock.install();
    const demo = page.frameLocator(up);
    const retry = button(page, zh.demo.retry);
    // The script that starts it, a part it loads later, and an answer that never comes.
    const broken = [
      [/demo\/assets\/index-/, "abort"],
      [/demo\/assets\/Reader-/, "abort"],
      [/demo\/assets\/Reader-/, "wait"],
    ];
    for (const [i, [file, how]] of broken.entries()) {
      const block = (route) => (how === "abort" ? route.abort() : undefined);
      await page.route(file, block);
      if (i) await button(page, zh.demo.reset).click();
      else await page.goto(base);
      if (how === "wait") {
        // Nothing around it works before it is there.
        await page.waitForRequest(file);
        assert.ok(await button(page, zh.demo.play).isDisabled());
        assert.ok(await page.locator(".chip:visible").first().isDisabled());
        await page.clock.fastForward(21_000);
      }
      await retry.waitFor();
      assert.ok(await page.locator(".poster").isVisible());
      assert.ok(await button(page, zh.demo.play).isDisabled());
      await page.unroute(file, block);
      await retry.click();
      await showing(demo.locator("button.timestamp", { hasText: "02:16" }));
      assert.ok(await retry.isHidden());
      assert.ok(await button(page, zh.demo.play).isEnabled());
    }
  });

  test("the demo passes the accessibility checks in every state", async (t) => {
    const { page } = await withDemo(t);
    const frame = page.frames().find((item) => item.url().includes("/demo/"));
    const issues = {};
    for (const scene of [
      "read",
      "record",
      "tutor",
      "exam",
      ...Object.keys(zh.demo.scenes),
    ]) {
      await frame.goto(`${base}demo/?scene=${scene}`);
      await page.waitForTimeout(900);
      await frame.evaluate(axe.source);
      const found = await frame.evaluate(async () => {
        const { violations } = await window.axe.run(document, {
          runOnly: ["wcag2a", "wcag2aa", "wcag21a", "wcag21aa", "wcag22aa"],
        });
        return violations.map(({ id, nodes }) => [id, nodes[0].html]);
      });
      if (found.length) issues[scene] = found;
    }
    assert.deepEqual(issues, {});
  });
});

describe("the demo by itself", { concurrency: 6, timeout: 70_000 }, () => {
  const ids = Object.keys(zh.demo.tabs);
  for (const [i, id] of ids.entries()) {
    const page_ = i % 2 ? en : zh;
    test(`plays ${id} to the end (${page_.lang})`, {
      timeout: 70_000,
    }, async (t) => {
      const { page } = await withDemo(t, {
        tour: true,
        path: page_.path,
        viewport: i % 2 ? phone : desktop,
      });
      if (i) {
        await page.locator(`#tab-${id}`).click();
        await page.locator(up).waitFor();
        await button(page, page_.demo.play).click();
      }
      // It waits for its first target to be on the visitor's screen.
      if (i % 2) await intoView(page);
      for (const [step, words] of Object.entries(page_.demo.steps))
        if (step.startsWith(`${id}-`)) await caption(page, words);
      const next = page.locator(
        `#tab-${ids[(i + 1) % ids.length]}[aria-selected="true"]`,
      );
      await next.waitFor({ timeout: 25_000 });
    });
  }

  test("stops at the first press, which already counts", async (t) => {
    const { page, demo } = await withDemo(t, { tour: true });
    await caption(page, zh.demo.steps["read-time"]);
    // Scrolling past does not stop it.
    await page.locator(".screen").hover();
    const from = await page.evaluate(() => scrollY);
    await page.mouse.wheel(0, 150);
    await page.waitForFunction((y) => scrollY === y + 150, from);
    assert.ok(await button(page, zh.demo.pause).isVisible());
    const next = await button(demo, "下一頁").boundingBox();
    await page.mouse.click(next.x + 5, next.y + 5);
    await showing(demo.getByRole("heading", { name: "上弦與下弦" }));
    await caption(page, zh.demo.tabs.read.try);
    await page.waitForTimeout(4000);
    assert.equal(await demo.locator("video").count(), 0);
    // It can be played again.
    await button(page, zh.demo.play).click();
    await showing(demo.locator("video"));
  });

  test("starts once its first target is in sight", async (t) => {
    const { page, demo } = await withDemo(t, { tour: true, viewport: phone });
    await page.waitForTimeout(5000);
    assert.equal(await demo.locator("video").count(), 0);
    await intoView(page);
    await showing(demo.locator("video"));
  });

  test("pauses on request and out of sight, players and clocks too", async (t) => {
    const { page, demo } = await withDemo(t, { tour: true });
    await showing(demo.locator("video"));
    const time = () => demo.locator("video").evaluate((v) => v.currentTime);
    const stands = async (read) => {
      const from = await read();
      await page.waitForTimeout(2500);
      assert.equal(await read(), from);
    };
    await button(page, zh.demo.pause).click();
    await stands(time);
    await button(page, zh.demo.resume).click();
    await page.locator("footer").scrollIntoViewIfNeeded();
    await demo.locator("html[data-held]").waitFor({ state: "attached" });
    await stands(time);
    await page.evaluate(() => scrollTo(0, 0));
    await demo.locator("html:not([data-held])").waitFor();

    await tab(page, zh.demo.tabs.record.name).click();
    await button(demo, "測試麥克風").waitFor();
    await button(page, zh.demo.play).click();
    const timer = demo.locator("p.nums").first();
    await timer.waitFor();
    await button(page, zh.demo.pause).click();
    await stands(() => demo.locator("section").first().textContent());
    await button(page, zh.demo.resume).click();
    // The time that stood still is not counted.
    await showing(demo.getByText(/^0?0:0[1-4]$/));
  });

  test("starting over ends what was going on", async (t) => {
    const { page, demo } = await withDemo(t);
    await tab(page, zh.demo.tabs.exam.name).click();
    await demo.locator("label", { hasText: "下弦月" }).click();
    await button(page, zh.demo.tabs.exam.help.sample).click();
    await intoView(page);
    await button(demo, "交卷並對答案").click();
    await button(demo, "請 AI 批改").click();
    await button(page, zh.demo.reset).click();
    await showing(demo.getByLabel("第 2 題的答案"));
    await page.waitForTimeout(2500);
    assert.equal(await demo.getByLabel("第 2 題的答案").inputValue(), "");
    assert.equal(await demo.getByText("批改失敗").count(), 0);
  });

  test("does not start for people who asked for less motion", async (t) => {
    const { page, demo } = await withDemo(t);
    assert.ok(await button(page, zh.demo.play).isVisible());
    await page.waitForTimeout(5000);
    assert.equal(await demo.locator("video").count(), 0);
    assert.ok(await demo.locator("#hand").isHidden());
  });

  test("leaves nothing in the browser and takes no focus", async (t) => {
    const { page, demo } = await withDemo(t, { tour: true });
    await showing(demo.locator("video"));
    assert.equal(
      await page.evaluate(() => document.activeElement.tagName),
      "BODY",
    );
    assert.equal(await page.evaluate(() => scrollY), 0);
    await stored(page);
  });
});
