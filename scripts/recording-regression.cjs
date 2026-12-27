// Opt in with a fresh local test server, isolated courses and synthetic speech only.
const assert = require("node:assert/strict");
const path = require("node:path");
const { chromium } = require("playwright");

const url = process.env.RECORDING_URL;
const fixtures = process.env.RECORDING_FIXTURES;
const button = (page, name) => page.getByRole("button", { name, exact: true });
const testName = "合成語音測試";
const timeout = 180000;

async function capture(file, recover, video) {
  const browser = await chromium.launch({
    executablePath: process.env.RECORDING_BROWSER || undefined,
    args: [
      "--use-fake-ui-for-media-stream",
      "--use-fake-device-for-media-stream",
      "--auto-select-desktop-capture-source=Entire screen",
      `--use-file-for-fake-audio-capture=${path.resolve(fixtures, file)}`,
    ],
  });
  const context = await browser.newContext({
    viewport: { width: 1120, height: 820 },
  });
  let page = await context.newPage();
  const errors = [];
  context.on("weberror", (e) => errors.push(e.error().message));
  try {
    await page.goto(url);
    await page.getByText("錄製", { exact: true }).first().click();
    await page.getByPlaceholder("留空會用錄製日期與時間").fill(testName);
    if (video) await button(page, "畫面與聲音").click();
    await button(page, video ? "分享畫面並測試音訊" : "測試麥克風").click();
    await page
      .getByText("收到聲音", { exact: true })
      .first()
      .waitFor({ timeout: 10000 });
    const warning = page.getByRole("checkbox");
    if (await warning.count()) await warning.check();
    await page.screenshot({ path: path.join(fixtures, "preview.png") });
    const created = page.waitForResponse(
      (r) =>
        r.url().endsWith("/api/recordings") && r.request().method() === "POST",
    );
    await button(page, "開始錄製").click();
    const record = await (await created).json();
    await button(page, "停止並儲存").waitFor();
    console.log("Recording started", record.kind);
    const endpoint = `${url}/api/recordings/${record.id}`;
    if (recover) {
      await page.waitForTimeout(5000);
      const saved = await (await context.request.get(endpoint)).json();
      assert.ok(saved.nextChunk > 0);
      assert.ok(saved.active && saved.protected);
      const other = await browser.newPage();
      try {
        await other.goto(url + "/record");
        await other.getByText("錄製中", { exact: true }).waitFor();
        assert.equal(await button(other, "復原並儲存").count(), 0);
        assert.equal(await button(other, "捨棄").count(), 0);
        assert.equal(
          (
            await other.request.post(endpoint + "/finish", {
              data: { chunks: saved.nextChunk },
            })
          ).status(),
          409,
        );
        assert.equal((await other.request.delete(endpoint)).status(), 409);
        console.log("Second profile blocked");
      } finally {
        await other.close();
      }
      await context.setOffline(true);
      await page.waitForTimeout(19400);
      await page.getByText(/上傳中斷/).waitFor({ timeout: 3000 });
      await page.close();
      await context.setOffline(false);
      page = await context.newPage();
      await page.goto(url + "/record");
      const download = page.waitForEvent("download");
      await button(page, "匯出本機分段").click();
      const tail = await download;
      assert.match(tail.suggestedFilename(), /-from-\d+\.bin$/);
      assert.ok((await tail.createReadStream()).readable);
      await button(page, "復原並儲存").click();
      await page.waitForURL(url + "/record/" + record.id);
      const after = await (await context.request.get(endpoint)).json();
      assert.ok(after.nextChunk > saved.nextChunk);
      console.log("Recovered chunks", saved.nextChunk, after.nextChunk);
    } else {
      await page.waitForTimeout(video ? 6500 : 25000);
      await button(page, "停止並儲存").click();
      await page.waitForURL(url + "/record/" + record.id);
    }
    await page
      .getByText("逐字稿", { exact: true })
      .or(button(page, "重新處理"))
      .waitFor({ timeout });
    const done = await (await context.request.get(endpoint)).json();
    assert.equal(done.state, "ready");
    const report = await (
      await context.request.get(endpoint + "/result")
    ).json();
    console.log(
      "Ready",
      done.kind,
      report.speakers.map((s) => [s.id, s.match, s.canEnroll]),
      report.segments.length,
    );
    if (video) {
      await page.locator("video").waitFor();
      await page.waitForFunction(() => {
        const video = document.querySelector("video");
        return (
          video.videoWidth > 0 && video.querySelector("track").readyState === 2
        );
      });
      assert.equal(
        await page
          .locator("video")
          .evaluate((media) => media.textTracks[0].cues.length),
        report.segments.length,
      );
      assert.ok(done.mediaUrl.endsWith(".webm"));
      await page.goto(url + "/record");
      page.once("dialog", (dialog) => dialog.accept());
      await page
        .getByRole("listitem")
        .filter({ has: button(page, "刪除") })
        .first()
        .getByRole("button", { name: "刪除" })
        .click();
      await page.waitForFunction(
        async (path) => (await fetch(path)).status === 404,
        endpoint,
      );
      assert.equal(
        (await context.request.get(url + done.mediaUrl)).status(),
        404,
      );
      console.log("Published video deleted");
    } else {
      assert.ok(report.speakers.length >= 2);
      assert.ok(
        new Set(report.segments.map((s) => s.speaker).filter(Boolean)).size >=
          2,
      );
      await page.getByRole("button", { name: /播放 / }).last().click();
      await page.waitForFunction(
        () => document.querySelector("audio").currentTime > 0,
      );
      if (recover) {
        const target = report.speakers.find((s) => s.canEnroll);
        assert.ok(target);
        assert.equal(target.id, "s1");
        await button(page, "編輯" + target.name).click();
        await page.getByLabel("姓名", { exact: true }).fill("測試講師");
        await page.getByPlaceholder("老師、學生或主持人").fill("主持人");
        await page.getByRole("checkbox").check();
        await button(page, "儲存").click();
        await page.getByText("已儲存聲紋").waitFor();
        const entries = await (
          await context.request.get(url + "/api/voiceprints")
        ).json();
        assert.equal(entries.length, 1);
        assert.ok(!("vectors" in entries[0]));
      } else {
        assert.equal(
          report.speakers.filter(
            (s) => s.match === "automatic" && s.name === "測試講師",
          ).length,
          1,
        );
        await page.getByText("聲紋自動辨識").waitFor();
        const known = report.speakers.find((s) => s.match === "automatic");
        assert.ok(
          report.segments.some(
            (s) => s.speaker === known.id && /memory|processor/i.test(s.text),
          ),
        );
        // Unlink the automatic label, then explicitly save a second sample.
        await button(page, "編輯測試講師").click();
        await page.getByLabel("姓名", { exact: true }).fill("待確認");
        await button(page, "儲存").click();
        await button(page, "編輯待確認").click();
        await page.getByLabel("姓名", { exact: true }).fill("測試講師");
        await page.getByRole("checkbox").check();
        page.once("dialog", async (dialog) => {
          assert.match(dialog.message(), /加入既有樣本/);
          await dialog.accept();
        });
        await button(page, "儲存").click();
        await page.getByText("已儲存聲紋").waitFor();
        const updated = await (
          await context.request.get(url + "/api/voiceprints")
        ).json();
        assert.deepEqual(
          updated.map((person) => person.samples),
          [2],
        );
        console.log("Confirmed a second sample for the same person");
        const destination = await (
          await context.request.post(url + "/api/courses", {
            data: { title: "測試課程" },
          })
        ).json();
        await button(page, "改名或移動").click();
        await page.getByLabel("錄製名稱", { exact: true }).fill("第二次討論");
        await page.getByLabel("所屬課程").selectOption(destination.id);
        await button(page, "移動並儲存").click();
        await page.getByRole("heading", { name: "第二次討論" }).waitFor();
        const moved = await (await context.request.get(endpoint)).json();
        assert.equal(moved.course, destination.id);
        assert.ok(
          (
            await context.request.get(url + moved.mediaUrl, {
              headers: { Range: "bytes=0-20" },
            })
          ).status() === 206,
        );
      }
      await page.evaluate(() => window.scrollTo(0, 0));
      await page.screenshot({
        path: path.join(fixtures, "report.png"),
        animations: "disabled",
      });
      await page.setViewportSize({ width: 390, height: 844 });
      assert.ok(
        await page.evaluate(
          () => document.documentElement.scrollWidth <= innerWidth,
        ),
      );
    }
    assert.deepEqual(errors, []);
  } catch (error) {
    if (!page.isClosed()) {
      console.log(
        (await page.locator("body").innerText()).slice(0, 360),
        errors,
      );
      await page.screenshot({ path: path.join(fixtures, "failure.png") });
    }
    throw error;
  } finally {
    await browser.close();
  }
}

async function missingSharedSound() {
  const browser = await chromium.launch({
    executablePath: process.env.RECORDING_BROWSER || undefined,
    args: [
      "--use-fake-ui-for-media-stream",
      "--use-fake-device-for-media-stream",
      "--auto-select-desktop-capture-source=Entire screen",
    ],
  });
  try {
    const page = await browser.newPage();
    await page.addInitScript(() => {
      const devices = navigator.mediaDevices;
      const display = devices.getDisplayMedia.bind(devices);
      devices.getDisplayMedia = async (options) =>
        display({ ...options, audio: false });
    });
    await page.goto(url + "/record");
    await button(page, "畫面與聲音").click();
    await button(page, "分享畫面並測試音訊").click();
    await page.getByText("未分享音訊").waitFor();
    assert.ok(await button(page, "開始錄製").isDisabled());
    await page.getByRole("checkbox").check();
    assert.ok(await button(page, "開始錄製").isEnabled());
    await button(page, "關閉預覽").click();
    console.log("Missing shared audio requires acknowledgment");
  } finally {
    await browser.close();
  }
}

(async () => {
  assert.ok(["127.0.0.1", "localhost"].includes(new URL(url).hostname));
  assert.deepEqual(
    await (await fetch(url + "/api/courses")).json(),
    [],
    "Use an empty fixture root",
  );
  await missingSharedSound();
  await capture("first.wav", true, false);
  await capture("second.wav", false, false);
  await capture("first.wav", false, true);
})().catch((error) => {
  console.error(error);
  process.exitCode = 1;
});
