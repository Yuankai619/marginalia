import assert from "node:assert/strict";
import test from "node:test";
import { load } from "./load-ts.mjs";

const storage = (refuse = () => false) =>
  new Proxy(new Map(), {
    get: (map, name) =>
      ({
        getItem: (key) => map.get(key) ?? null,
        setItem: (key, value) => {
          if (refuse()) throw new DOMException("full", "QuotaExceededError");
          map.set(key, value);
        },
        removeItem: (key) => map.delete(key),
      })[name],
    ownKeys: (map) => [...map.keys()],
    getOwnPropertyDescriptor: () => ({ enumerable: true, configurable: true }),
  });
let full = false;
globalThis.localStorage = storage(() => full);

/** Every load is its own browser tab: its own session, page events and channel. */
const channels = [];
globalThis.BroadcastChannel = class extends EventTarget {
  constructor() {
    super();
    channels.push(this);
  }
  postMessage(data) {
    for (const other of channels)
      if (other !== this && !other.closed)
        queueMicrotask(() =>
          other.dispatchEvent(new MessageEvent("message", { data })),
        );
  }
};
async function openTab(session = storage()) {
  globalThis.sessionStorage = session;
  globalThis.window = new EventTarget();
  const page = globalThis.window;
  const lib = await load("keep", `tab-${Math.random()}`);
  const channel = channels.at(-1);
  return {
    ...lib,
    session,
    close() {
      globalThis.sessionStorage = session;
      page.dispatchEvent(new Event("pagehide"));
      channel.closed = true;
    },
  };
}
const draft = (markdown, version = "v1") => ({ markdown, base: "舊", version });
const text = (value) => value && value.markdown;

test("each deck of each course has its own place", async () => {
  const { places, rememberPlace } = await openTab();
  rememberPlace("os", "l1", 3);
  rememberPlace("os", "l2", 5);
  rememberPlace("ds", "l1", 9);
  assert.deepEqual(places("os"), { l1: 3, l2: 5 });
  assert.deepEqual(places("new"), {});
});
test("a draft is kept until it is saved or dropped", async () => {
  const { keepDraft, keptDraft } = await openTab();
  keepDraft(["os", "l1", 3], draft("新"));
  const kept = keptDraft(["os", "l1", 3]);
  assert.equal(kept.markdown, "新");
  assert.equal(kept.version, "v1");
  assert.equal(keptDraft(["os", "l1", 4]), null);
  keepDraft(["os", "l1", 3], null);
  assert.equal(keptDraft(["os", "l1", 3]), null);
});
test("nothing to restore when the text is unchanged or the entry is damaged", async () => {
  const { keepDraft, adoptDraft, keptDraft } = await openTab();
  keepDraft(["a"], { markdown: "同", base: "同", version: null });
  assert.equal(keptDraft(["a"]), null);
  localStorage.setItem("marginalia:draft:b@x", "{broken");
  localStorage.setItem("marginalia:draft:c@x", '{"base":"x"}');
  assert.equal(await adoptDraft(["b"]), null);
  assert.equal(await adoptDraft(["c"]), null);
});
test("a reload finds its own draft", async () => {
  const before = await openTab();
  before.keepDraft(["reload"], draft("打到一半"));
  before.close();
  const after = await openTab(before.session);
  assert.equal(text(after.keptDraft(["reload"])), "打到一半");
});
test("two open tabs keep separate drafts and leave each other's alone", async () => {
  const one = await openTab();
  one.keepDraft(["two"], draft("甲"));
  // A duplicated tab starts with a copy of the first one's session storage.
  const two = await openTab(one.session);
  assert.equal(two.keptDraft(["two"]), null);
  assert.equal(await two.adoptDraft(["two"]), null);
  two.keepDraft(["two"], draft("乙"));
  two.keepDraft(["two"], null);
  assert.equal(text(one.keptDraft(["two"])), "甲");
});
test("the newest draft of a closed tab is taken over once", async () => {
  const one = await openTab();
  one.keepDraft(["left"], draft("較舊"));
  one.close();
  await new Promise((resolve) => setTimeout(resolve, 5));
  const two = await openTab();
  two.keepDraft(["left"], draft("較新", "v7"));
  two.close();
  const three = await openTab();
  const taken = await three.adoptDraft(["left"]);
  assert.equal(taken.markdown, "較新");
  assert.equal(taken.version, "v7");
  assert.equal(text(three.keptDraft(["left"])), "較新");
  const four = await openTab();
  assert.equal(text(await four.adoptDraft(["left"])), "較舊");
});
test("says so when the browser cannot store the draft", async () => {
  const { keepDraft } = await openTab();
  assert.equal(keepDraft(["full"], draft("小")), true);
  full = true;
  assert.equal(keepDraft(["full"], draft("大")), false);
  full = false;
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
