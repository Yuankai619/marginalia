import assert from "node:assert/strict";
import test from "node:test";
import { load } from "./load-ts.mjs";

const { uploadProgress } = await load("upload");

test("leaving can only stop a transfer while there are bytes left to send", () => {
  assert.equal(uploadProgress(null), null);
  assert.equal(uploadProgress(0).canCancel, true);
  const lastChunk = uploadProgress(0.999);
  assert.equal(lastChunk.canCancel, true);
  assert.equal(lastChunk.percent, 99);
  const processing = uploadProgress(1);
  assert.equal(processing.canCancel, false);
  assert.equal(processing.title, "正在整理檔案");
  assert.match(processing.hint, /離開.*繼續整理/);
});
