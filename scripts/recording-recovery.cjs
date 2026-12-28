// Opt-in crash recovery test on a fresh loopback server and disposable Chromium profile.
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const { once } = require("node:events");
const { chromium } = require("playwright");

const url = process.env.RECORDING_URL;
const fixtures = process.env.RECORDING_FIXTURES;
const button = (page, name) => page.getByRole("button", { name, exact: true });

function launch(profile) {
  return chromium.launchPersistentContext(profile, {
    executablePath: process.env.RECORDING_BROWSER || undefined,
    args: [
      "--use-fake-ui-for-media-stream",
      "--use-fake-device-for-media-stream",
      "--disable-breakpad",
      "--use-file-for-fake-audio-capture=" + path.join(fixtures, "first.wav"),
    ],
  });
}

async function migrate(page) {
  await page.goto(url + "/src/recordings/api.ts");
  const migrated = await page.evaluate(async () => {
    const id = "a".repeat(32);
    const key = "marginalia-recording-writer-" + id;
    localStorage.setItem(key, "b".repeat(32));
    await new Promise((resolve, reject) => {
      const req = indexedDB.open("marginalia-recordings", 1);
      req.onupgradeneeded = () => {
        const parts = req.result.createObjectStore("parts", {
          keyPath: ["id", "index"],
        });
        parts.put({ id, index: 1, blob: new Blob(["legacy"]) });
      };
      req.onsuccess = () => {
        req.result.close();
        resolve();
      };
      req.onerror = reject;
    });
    const { pendingParts, spool, writerFor } = await import(
      "/src/recordings/spool.ts"
    );
    const before = await pendingParts();
    const migrated = writerFor(id);
    const queue = await spool(id);
    let sent = false;
    window.fetch = async (_, options) => {
      sent = options.headers["X-Recording-Writer"] === "b".repeat(32);
      return new Response(null, { status: 204 });
    };
    await queue.discard();
    queue.close();
    const after = await pendingParts();
    return (
      sent &&
      !localStorage.getItem(key) &&
      migrated &&
      before.ids.includes(id) &&
      !writerFor(id) &&
      !after.ids.includes(id)
    );
  });
  assert.ok(migrated);
  console.log("Migrated v1 writer and queued bytes, then discarded both");
}

async function start(page) {
  await page.addInitScript(() => {
    let committed = false;
    const add = IDBObjectStore.prototype.add;
    IDBObjectStore.prototype.add = function (...args) {
      const tx = this.transaction;
      if (this.name === "writers" && tx.durability === "strict")
        tx.addEventListener("complete", () => {
          committed = true;
        });
      return add.apply(this, args);
    };
    const start = MediaRecorder.prototype.start;
    MediaRecorder.prototype.start = function (...args) {
      window.writerCommitted = committed;
      return start.apply(this, args);
    };
  });
  await page.goto(url + "/record");
  await button(page, "測試麥克風").click();
  await page.getByText("收到聲音", { exact: true }).first().waitFor();
  const created = page.waitForResponse(
    (r) =>
      r.url().endsWith("/api/recordings") && r.request().method() === "POST",
  );
  await button(page, "開始錄製").click();
  const item = await (await created).json();
  await button(page, "停止並儲存").waitFor();
  assert.ok(
    await page.evaluate(
      () =>
        window.writerCommitted &&
        !Object.keys(localStorage).some((k) =>
          k.startsWith("marginalia-recording-writer-"),
        ),
    ),
  );
  return item.id;
}

async function confirmedClick(page, action, confirm) {
  let native = false;
  const accept = (dialog) => {
    native = true;
    return dialog.accept();
  };
  page.once("dialog", accept);
  await button(page, action).click();
  page.off("dialog", accept);
  if (!native) await button(page, confirm).click();
}

async function recover(page, id, force) {
  const api = url + "/api/recordings/" + id;
  const finish = page.waitForResponse(
    (r) =>
      r.url().startsWith(api + "/finish") && r.request().method() === "POST",
  );
  let uploads = 0;
  page.on("request", (r) => {
    if (r.url().startsWith(api + "/chunks/")) uploads++;
  });
  if (force) await confirmedClick(page, "復原並儲存", "已停止，繼續");
  else await button(page, "復原並儲存").click();
  const response = await finish;
  assert.ok(response.ok());
  assert.equal(response.url().endsWith("?force=true"), force);
  assert.equal(uploads, 0);
  await page.waitForURL(url + "/record/" + id);
  await page.getByText("逐字稿", { exact: true }).waitFor({ timeout: 90000 });
  const record = await (await page.request.get(api)).json();
  assert.equal(record.state, "ready");
  assert.equal(record.nextChunk, 1);
  assert.equal(
    await page.evaluate(async (id) => {
      const { pendingParts, writerFor } = await import(
        "/src/recordings/spool.ts"
      );
      await pendingParts();
      return writerFor(id);
    }, id),
    false,
  );
  assert.ok((await page.request.delete(api)).ok());
  await page.reload();
  await page.getByText("找不到錄製紀錄", { exact: true }).waitFor();
}

// Run last. Upgrading this disposable profile makes it unreadable by v2.
async function upgradeDuringCapture(page) {
  await page.goto(url + "/src/recordings/api.ts");
  const stored = await page.evaluate(async () => {
    const { spool } = await import("/src/recordings/spool.ts");
    const id = "c".repeat(32);
    const queue = await spool(id, { writer: "d".repeat(32) });
    const next = indexedDB.open("marginalia-recordings", 3);
    try {
      await new Promise((resolve, reject) => {
        next.onblocked = resolve;
        next.onupgradeneeded = () => reject(new Error("Closed an active writer"));
        next.onerror = () => reject(next.error);
      });
      await queue.add(0, new Blob(["after upgrade request"]));
    } finally {
      queue.close();
    }
    return new Promise((resolve, reject) => {
      next.onerror = () => reject(next.error);
      next.onsuccess = () => {
        const db = next.result;
        const read = db.transaction("parts").objectStore("parts").get([id, 0]);
        read.onsuccess = () => resolve(read.result.blob.text());
        read.onerror = () => reject(read.error);
        db.close();
      };
    });
  });
  assert.equal(stored, "after upgrade request");
  console.log("Deferred IndexedDB upgrade until the active writer closed");
}

async function main() {
  assert.ok(["127.0.0.1", "localhost"].includes(new URL(url).hostname));
  for (const name of ["courses", "recordings"]) {
    const response = await fetch(url + "/api/" + name);
    assert.deepEqual(await response.json(), [], "Use a fresh fixture root");
  }
  const profile = fs.mkdtempSync(path.join(fixtures, "crash-profile-"));
  let context = await launch(profile);
  try {
    let page = context.pages()[0];
    await migrate(page);
    const first = await start(page);
    const browser = context.browser();
    const cdp = await browser.newBrowserCDPSession();
    await page.waitForTimeout(3000);
    const closed = once(browser, "disconnected");
    await cdp.send("Browser.crash").catch(() => {});
    await closed;
    context = await launch(profile);
    page = context.pages()[0];
    await page.goto(url + "/record");
    await button(page, "復原並儲存").waitFor({ timeout: 5000 });
    const get = async (id) =>
      (await page.request.get(url + "/api/recordings/" + id)).json();
    assert.equal((await get(first)).active, true);
    await recover(page, first, false);
    console.log(
      "Recovered immediately after crashing Chromium at three seconds",
    );

    // Lose the writer and the network separately, leaving one acknowledged prefix.
    await page.route("**/chunks/1", (r) => r.abort());
    const second = await start(page);
    await page.getByText(/上傳中斷/).waitFor({ timeout: 10000 });
    await page.close();
    page = await context.newPage();
    await page.goto(url + "/src/recordings/api.ts");
    await page.evaluate(async (id) => {
      await new Promise((resolve, reject) => {
        const req = indexedDB.open("marginalia-recordings");
        req.onsuccess = () => {
          const tx = req.result.transaction("writers", "readwrite");
          tx.objectStore("writers").delete(id);
          tx.oncomplete = () => {
            req.result.close();
            resolve();
          };
          tx.onabort = reject;
        };
        req.onerror = reject;
      });
    }, second);
    await page.goto(url + "/record");
    await page.getByText("錄製中", { exact: true }).waitFor();
    assert.equal(await button(page, "復原並儲存").count(), 0);
    await button(page, "復原並儲存").waitFor({ timeout: 23000 });
    assert.equal((await get(second)).active, false);
    await recover(page, second, true);
    await page.goto(url + "/record");
    const download = page.waitForEvent("download");
    await button(page, "匯出本機分段").click();
    const tail = await download;
    assert.match(tail.suggestedFilename(), /-from-1\.bin$/);
    assert.ok(fs.statSync(await tail.path()).size > 0);
    await confirmedClick(page, "清除本機分段", "清除");
    await button(page, "匯出本機分段").waitFor({ state: "hidden" });
    console.log(
      "Forced recovery saved only the prefix and kept the local tail for export",
    );
    await upgradeDuringCapture(page);
  } finally {
    await context.close();
    fs.rmSync(profile, { recursive: true, force: true });
  }
}

main().catch((e) => {
  console.error(e);
  process.exitCode = 1;
});
