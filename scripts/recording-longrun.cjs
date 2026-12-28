// Opt-in Linux soak test. Use isolated local services, synthetic speech and fake devices.
const assert = require("node:assert/strict");
const { execFileSync } = require("node:child_process");
const fs = require("node:fs");
const path = require("node:path");
const { setTimeout: sleep } = require("node:timers/promises");
const { chromium } = require("playwright");

const url = process.env.RECORDING_URL;
const serverPid = Number(process.env.RECORDING_SERVER_PID);
const file = path.join(process.env.RECORDING_FIXTURES, "clean.wav");
const duration = 3660;
const button = (page, name) => page.getByRole("button", { name, exact: true });
const seconds = (start) => Math.round((performance.now() - start) / 1000);

async function get(route) {
  const response = await fetch(url + "/api" + route, {
    signal: AbortSignal.timeout(30000),
  });
  assert.equal(response.status, 200);
  return response.json();
}

// Sum resident memory for each process tree. PSS apportions shared pages.
function memory(root) {
  const rows = execFileSync("ps", ["-eo", "pid=,ppid=,rss="], {
    encoding: "utf8",
  })
    .trim()
    .split("\n")
    .map((row) => row.trim().split(/\s+/).map(Number));
  const pids = [root];
  let rss = 0,
    pss = 0;
  for (const pid of pids) {
    for (const [id, parent, size] of rows) {
      if (parent === pid) pids.push(id);
      if (id === pid) rss += size;
    }
    try {
      const data = fs.readFileSync(`/proc/${pid}/smaps_rollup`, "utf8");
      pss += Number(data.match(/^Pss:\s+(\d+)/m)[1]);
    } catch (err) {
      if (!["ENOENT", "ESRCH"].includes(err.code)) throw err;
    }
  }
  return { rssMiB: Math.round(rss / 1024), pssMiB: Math.round(pss / 1024) };
}

function mean(samples) {
  return Object.fromEntries(
    Object.keys(samples[0]).map((key) => [
      key,
      Math.round(samples.reduce((sum, row) => sum + row[key], 0) / samples.length),
    ]),
  );
}

async function main() {
  assert.ok(["127.0.0.1", "localhost"].includes(new URL(url).hostname));
  assert.ok(Number.isInteger(serverPid) && serverPid > 1);
  assert.ok(memory(serverPid).rssMiB > 0);
  assert.deepEqual(await get("/courses"), [], "Use an empty fixture root");
  assert.deepEqual(await get("/recordings"), []);
  assert.ok(fs.existsSync(file));
  const server = await chromium.launchServer({
    executablePath: process.env.RECORDING_BROWSER || undefined,
    args: [
      "--use-fake-ui-for-media-stream",
      "--use-fake-device-for-media-stream",
      "--auto-select-desktop-capture-source=Entire screen",
      `--use-file-for-fake-audio-capture=${file}`,
    ],
  });
  const peaks = {};
  const firstMinute = [];
  const lastMinute = [];
  function sample(phase) {
    const browser = memory(server.process().pid);
    const backend = memory(serverPid);
    const current = {
      browserRSS: browser.rssMiB,
      browserPSS: browser.pssMiB,
      backendRSS: backend.rssMiB,
      backendPSS: backend.pssMiB,
    };
    if (phase === "capture") {
      // Keep one minute at each end, sampled every five seconds.
      if (firstMinute.length < 12) firstMinute.push(current);
      lastMinute.push(current);
      if (lastMinute.length > 12) lastMinute.shift();
    }
    const peak = (peaks[phase] ??= {});
    for (const [key, value] of Object.entries(current))
      peak[key] = Math.max(value, peak[key] || 0);
    return current;
  }
  try {
    const browser = await chromium.connect(server.wsEndpoint());
    const page = await browser.newPage();
    await page.addInitScript(() => {
      const media = navigator.mediaDevices;
      const display = media.getDisplayMedia.bind(media);
      media.getDisplayMedia = (options) =>
        display({ ...options, audio: false });
    });
    await page.goto(url + "/record");
    await page
      .getByPlaceholder("留空會用錄製日期與時間")
      .fill("合成語音長時間測試");
    await button(page, "畫面與聲音").click();
    await button(page, "分享畫面並測試音訊").click();
    await page.getByText("收到聲音", { exact: true }).first().waitFor();
    await page.getByRole("checkbox").check();
    const created = page.waitForResponse(
      (r) =>
        r.url().endsWith("/api/recordings") && r.request().method() === "POST",
    );
    await button(page, "開始錄製").click();
    const item = await (await created).json();
    const route = "/recordings/" + item.id;
    const stop = button(page, "停止並儲存");
    await stop.waitFor();
    const start = performance.now();
    console.log(
      "Capture started",
      new Date().toISOString(),
      browser.version(),
      sample("capture"),
    );
    let nextLog = 10;
    while (performance.now() - start < duration * 1000) {
      await sleep(5000);
      const used = sample("capture");
      const elapsed = seconds(start);
      if (elapsed < nextLog) continue;
      nextLog += 60;
      const current = await get(route);
      console.log(
        "Capture",
        elapsed,
        "s",
        current.nextChunk,
        "chunks",
        current.bytes,
        "bytes",
        used,
      );
      assert.equal(current.state, "recording");
      assert.ok(await stop.isVisible());
    }
    const stopped = performance.now();
    await stop.click();
    console.log("Capture stopped", seconds(start), "s");
    await page.waitForURL(url + "/record/" + item.id, { timeout: 120000 });
    let last = 0;
    for (;;) {
      await sleep(2000);
      const current = await get(route);
      const used = sample("processing");
      if (current.state === "ready") {
        const elapsed = seconds(stopped);
        const course = await get("/courses/" + current.course);
        const video = course.videos.find((v) => v.id === current.video);
        const result = await get(route + "/result");
        const latest = result.segments.at(-1)?.end;
        console.log(
          "Ready",
          JSON.stringify({
            duration: video.duration,
            secondsAfterStop: elapsed,
            chunks: current.nextChunk,
            bytes: current.bytes,
            segments: result.segments.length,
            speakers: result.speakers.length,
            latest,
            peaks,
            captureFirstMinute: mean(firstMinute),
            captureLastMinute: mean(lastMinute),
          }),
        );
        assert.ok(video.duration >= 3600 && latest >= 3600);
        assert.ok(result.speakers.length >= 2 && result.segments.length > 500);
        return;
      }
      assert.equal(current.state, "processing");
      if (seconds(stopped) > last) {
        last = seconds(stopped) + 28;
        const job = await get("/jobs/" + current.job);
        console.log("Processing", seconds(stopped), "s", job.progress, used);
      }
      assert.ok(seconds(stopped) < 10800, "Analysis timeout");
    }
  } finally {
    await server.close();
  }
}
main().catch((err) => {
  console.error(err);
  process.exitCode = 1;
});
