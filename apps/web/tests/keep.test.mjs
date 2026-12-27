import assert from "node:assert/strict";
import test from "node:test";
import { load } from "./load-ts.mjs";

const store = new Map();
globalThis.localStorage = {
  getItem: (key) => store.get(key) ?? null,
  setItem: (key, value) => store.set(key, value),
  removeItem: (key) => store.delete(key),
};
const { keepDraft, keptDraft, places, rememberPlace } = await load("keep");

test("each deck of each course has its own place", () => {
  rememberPlace("os", "l1", 3);
  rememberPlace("os", "l2", 5);
  rememberPlace("ds", "l1", 9);
  assert.deepEqual(places("os"), { l1: 3, l2: 5 });
  assert.deepEqual(places("new"), {});
});
test("a draft is kept until it is saved or dropped", () => {
  keepDraft(["os", "l1", 3], { markdown: "新", base: "舊" });
  assert.deepEqual(keptDraft(["os", "l1", 3]), { markdown: "新", base: "舊" });
  assert.equal(keptDraft(["os", "l1", 4]), null);
  keepDraft(["os", "l1", 3], null);
  assert.equal(keptDraft(["os", "l1", 3]), null);
});
test("nothing to restore when the text is unchanged or the entry is damaged", () => {
  keepDraft(["a"], { markdown: "同", base: "同" });
  assert.equal(keptDraft(["a"]), null);
  store.set("marginalia:draft:b", "{broken");
  store.set("marginalia:draft:c", '{"base":"x"}');
  assert.equal(keptDraft(["b"]), null);
  assert.equal(keptDraft(["c"]), null);
});
