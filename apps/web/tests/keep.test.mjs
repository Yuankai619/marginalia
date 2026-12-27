import assert from "node:assert/strict";
import test from "node:test";
import { load } from "./load-ts.mjs";

const stored = new Map();
globalThis.localStorage = {
  getItem: (key) => stored.get(key) ?? null,
  setItem: (key, value) => stored.set(key, value),
};

test("each deck of each course has its own place", async () => {
  const { places, rememberPlace } = await load("keep");
  rememberPlace("os", "l1", 3);
  rememberPlace("os", "l2", 5);
  rememberPlace("ds", "l1", 9);
  assert.deepEqual(places("os"), { l1: 3, l2: 5 });
  assert.deepEqual(places("new"), {});
});
test("lines both versions share, in order", async () => {
  const { commonLines } = await load("diff");
  assert.deepEqual(commonLines("a\nb\nc", "a\nx\nc"), [
    [true, false, true],
    [true, false, true],
  ]);
  assert.deepEqual(commonLines("a\nb", "b\na\nb"), [
    [true, true],
    [false, true, true],
  ]);
  assert.deepEqual(commonLines("", "z"), [[false], [false]]);
});
