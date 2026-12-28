// Real Chromium tracks and IndexedDB. Only the upload endpoint is simulated.
const assert = require("node:assert/strict");
const { execFileSync } = require("node:child_process");
const { chromium } = require("playwright");

const url = process.env.RECORDING_URL;

async function interrupt(page, lost) {
  const capture = await page.evaluate(async (lost) => {
    const devices = navigator.mediaDevices;
    const mic = devices.getUserMedia.bind(devices);
    const display = devices.getDisplayMedia.bind(devices);
    const tracks = {};
    devices.getUserMedia = async (opts) => {
      const stream = await mic(opts);
      tracks.mic = stream.getAudioTracks()[0];
      return stream;
    };
    devices.getDisplayMedia = async (opts) => {
      const stream = await display({ ...opts, audio: false });
      tracks.screen = stream.getVideoTracks()[0];
      tracks.shared = (await mic({ audio: true })).getAudioTracks()[0];
      stream.addTrack(tracks.shared);
      return stream;
    };
    const { prepare } = await import("/src/recordings/capture.ts");
    const warnings = [];
    const source = await prepare(
      true,
      () => {},
      (message) => warnings.push(message),
    );
    const { recorder } = source;
    const chunks = [];
    recorder.ondataavailable = (e) => chunks.push(e.data);
    const stopped = new Promise((resolve) => {
      recorder.onstop = resolve;
    });
    const wait = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
    recorder.start(200);
    await wait(1100);
    const end = (track) => {
      track.stop();
      track.dispatchEvent(new Event("ended"));
    };
    for (const name of lost) end(tracks[name]);
    await wait(1900);
    const state = recorder.state;
    for (const track of Object.values(tracks)) {
      if (track.readyState === "live") end(track);
    }
    await Promise.race([stopped, wait(1500)]);
    const final = recorder.state;
    source.close();
    const data = await new Promise((resolve) => {
      const reader = new FileReader();
      reader.onload = () => resolve(reader.result);
      reader.readAsDataURL(new Blob(chunks));
    });
    return { state, final, warnings, data: data.split(",")[1] };
  }, lost);
  assert.equal(capture.state, "recording", lost.join(" + "));
  assert.equal(capture.final, "inactive");
  assert.ok(capture.warnings.length > 0);
  // WebM already supplies packet boundaries. Decode those exact packets and
  // treat an audio decoder failure as a failed test.
  const audio = execFileSync(
    "ffmpeg",
    [
      "-xerror",
      "-loglevel",
      "error",
      "-fflags",
      "+noparse+nofillin",
      "-i",
      "-",
      "-ar",
      "16000",
      "-ac",
      "1",
      "-f",
      "s16le",
      "-",
    ],
    { input: Buffer.from(capture.data, "base64") },
  );
  assert.ok(
    audio.length > 2.45 * 32000,
    "Audio must continue past interruption",
  );
  let power = 0;
  for (let byte = 64000; byte < audio.length; byte += 2) {
    power += (audio.readInt16LE(byte) / 32768) ** 2;
  }
  assert.ok(
    Math.sqrt(power / (audio.length / 2 - 32000)) > 0.003,
    "Remaining source must be audible",
  );
  console.log("Continued recording after losing", lost.join(" and "));
}

async function upload(page, status) {
  const result = await page.evaluate(async (status) => {
    const { spool } = await import("/src/recordings/spool.ts");
    const queue = await spool("a".repeat(32));
    let count = 0;
    let fail;
    const blocked = new Promise((resolve) => {
      fail = resolve;
    });
    window.fetch = async (_, options) => {
      if (options.method === "PUT" && ++count === 1) {
        await blocked;
        return Response.json({ detail: "Upload rejected" }, { status });
      }
      return Response.json({ nextChunk: 1 });
    };
    await queue.add(0, new Blob(["tail"]));
    const old = queue.drain().catch(() => {});
    const finish = queue.finish(1).then(
      () => true,
      () => false,
    );
    fail();
    const success = await finish;
    await old;
    if (status !== 503) await queue.drain().catch(() => {});
    queue.close();
    return { success, count };
  }, status);
  assert.deepEqual(
    result,
    status === 503 ? { success: true, count: 2 } : { success: false, count: 1 },
  );
  if (status === 404) {
    // The server no longer lists this recording. Its raw tail must still be recoverable.
    for (const name of ["recordings", "courses"]) {
      await page.route(`**/api/${name}`, (route) =>
        route.fulfill({ json: [] }),
      );
    }
    await page.goto(url + "/record");
    const download = page.waitForEvent("download");
    await page.getByRole("button", { name: "匯出本機分段" }).click();
    const stream = await (await download).createReadStream();
    const chunks = [];
    for await (const chunk of stream) chunks.push(chunk);
    assert.equal(Buffer.concat(chunks).toString(), "tail");
    await page.getByRole("button", { name: "清除本機分段" }).click();
    await page
      .getByRole("dialog")
      .getByRole("button", { name: "清除", exact: true })
      .click();
    await page
      .getByRole("button", { name: "匯出本機分段" })
      .waitFor({ state: "detached" });
  }
  console.log("Handled interrupted PUT", status);
}

(async () => {
  assert.ok(["127.0.0.1", "localhost"].includes(new URL(url).hostname));
  const browser = await chromium.launch({
    executablePath: process.env.RECORDING_BROWSER || undefined,
    args: [
      "--use-fake-ui-for-media-stream",
      "--use-fake-device-for-media-stream",
      "--auto-select-desktop-capture-source=Entire screen",
      `--use-file-for-fake-audio-capture=${process.env.RECORDING_FIXTURES}/first.wav`,
    ],
  });
  try {
    for (const test of [
      ["mic"],
      ["shared"],
      ["screen", "shared"],
      503,
      409,
      404,
    ]) {
      const page = await browser.newPage();
      try {
        await page.goto(url + "/src/recordings/api.ts");
        if (Array.isArray(test)) await interrupt(page, test);
        else await upload(page, test);
      } catch (error) {
        console.error(test, error.message);
        process.exitCode = 1;
      } finally {
        await page.close();
      }
    }
  } finally {
    await browser.close();
  }
})();
