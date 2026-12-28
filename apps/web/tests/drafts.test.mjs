// The rules at the top of src/lib/drafts.ts, one test or more for each.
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

const settle = () => new Promise((resolve) => setTimeout(resolve, 2));
/** Browser locks: one holder per name, given back when the holder settles or its tab goes away. */
const holders = new Map();
const locksOf = (tab) => ({
  async request(name, options, callback) {
    const run = callback ?? options;
    await settle();
    if (holders.has(name)) {
      if (options.ifAvailable) return run(null);
      return new Promise(() => {});
    }
    holders.set(name, tab);
    try {
      return await run({ name });
    } finally {
      holders.delete(name);
    }
  },
});

/** Every load is its own browser tab. Nothing here answers for a tab, so all of them count as busy. */
async function openTab({ session = storage(), locks = true } = {}) {
  const tab = {};
  globalThis.sessionStorage = session;
  globalThis.window = new EventTarget();
  Object.defineProperty(globalThis, "navigator", {
    configurable: true,
    value: { locks: locks ? locksOf(tab) : undefined },
  });
  const page = globalThis.window;
  const lib = await load("drafts", `tab-${Math.random()}`);
  await settle();
  return {
    ...lib,
    session,
    editor: () => new lib.DraftSession(),
    close({ crash = false } = {}) {
      globalThis.sessionStorage = session;
      if (!crash) page.dispatchEvent(new Event("pagehide"));
      for (const [name, holder] of holders)
        if (holder === tab) holders.delete(name);
    },
  };
}

/** A saved text on a server that refuses to replace a version it was not told about. */
function server(markdown = "舊") {
  const it = { now: { markdown, version: "v1" }, shown: undefined, saves: 0 };
  it.set = (text) => {
    it.saves++;
    it.now = { markdown: text, version: `v${it.saves + 1}` };
    return it.now;
  };
  it.target = (...parts) => ({
    parts,
    write: async (text, version) => {
      await it.wait;
      if (version !== (it.now?.version ?? null)) return { conflict: it.now };
      return { saved: it.set(text) };
    },
    show: (saved) => {
      it.shown = saved;
    },
  });
  return it;
}
const typed = (session) => session.state.open?.markdown;

test("text is kept on every change, until it is saved, typed back or discarded", async () => {
  const { editor, keptDraft } = await openTab();
  const note = server();
  const session = editor();
  session.start(note.target("a"), note.now);
  assert.equal(keptDraft(["a"]), null);
  session.change("新");
  assert.equal(keptDraft(["a"]).markdown, "新");
  assert.equal(keptDraft(["a"]).version, "v1");
  session.change("舊");
  assert.equal(keptDraft(["a"]), null);
  session.change("新");
  assert.equal(await session.save(), "saved");
  assert.equal(note.now.markdown, "新");
  assert.equal(note.shown.version, "v2");
  assert.equal(keptDraft(["a"]), null);
  assert.equal(await session.save(), "same");
  assert.equal(note.saves, 1);
  session.change("更新");
  session.discard();
  assert.equal(keptDraft(["a"]), null);
  session.change("編輯器關閉時又回報一次");
  assert.equal(session.state.open, null);
  assert.equal(keptDraft(["a"]), null);
});
test("damaged and unchanged entries are not drafts", async () => {
  const { keepDraft, keptDraft, strayDraft } = await openTab();
  keepDraft(["b"], { markdown: "同", base: "同", version: null });
  assert.equal(keptDraft(["b"]), null);
  localStorage.setItem("marginalia:draft:b@x", "{broken");
  localStorage.setItem("marginalia:draft:b@y", '{"base":"x"}');
  assert.equal(await strayDraft(["b"]), null);
});
test("a reload finds its own draft, on the version it was written on", async () => {
  const note = server();
  const before = await openTab();
  const typing = before.editor();
  typing.start(note.target("reload"), note.now);
  typing.change("打到一半");
  before.close();
  const after = await openTab(before);
  const session = after.editor();
  assert.equal(
    await session.restore(note.target("reload"), note.now),
    "restored",
  );
  assert.equal(typed(session), "打到一半");
  session.leave();
  note.set("別人改的");
  assert.equal(await session.restore(note.target("reload"), note.now), "changed");
  assert.equal(await session.save(), "conflict");
  assert.equal(session.state.conflict.markdown, "別人改的");
  assert.equal(note.now.markdown, "別人改的");
});
test("a page that has ended takes nothing, not even while it waits for the lock", async () => {
  const gone = await openTab();
  gone.keepDraft(["ended"], { markdown: "甲", base: "", version: null });
  gone.close();
  const { editor, strayDraft } = await openTab();
  const session = editor();
  let shown = true;
  const reading = session.restore(
    server().target("ended"),
    { markdown: "", version: null },
    () => shown,
  );
  shown = false;
  assert.equal(await reading, null);
  assert.equal(session.state.open, null);
  assert.equal((await strayDraft(["ended"])).draft.markdown, "甲");
});
test("the draft of an open tab stays there, however busy that tab is", async () => {
  const note = server();
  const one = await openTab();
  const first = one.editor();
  first.start(note.target("two"), note.now);
  first.change("甲");
  // A duplicated tab starts with a copy of the first one's session storage.
  const two = await openTab(one);
  const second = two.editor();
  assert.equal(await second.restore(note.target("two"), note.now), null);
  second.start(note.target("two"), note.now);
  second.change("乙");
  second.discard();
  assert.equal(one.keptDraft(["two"]).markdown, "甲");
  one.close();
  const again = await openTab(one);
  assert.equal(again.keptDraft(["two"]).markdown, "甲");
});
test("the newest draft of closed and crashed tabs moves over once", async () => {
  for (const [markdown, crash] of [
    ["較舊", false],
    ["較新", true],
  ]) {
    const tab = await openTab();
    tab.keepDraft(["left"], { markdown, base: "舊", version: "v7" });
    tab.close({ crash });
    await settle();
  }
  const three = await openTab();
  const found = await three.strayDraft(["left"]);
  assert.equal(found.copy, false);
  assert.equal(found.draft.markdown, "較新");
  assert.equal(found.draft.version, "v7");
  assert.equal(three.keptDraft(["left"]).markdown, "較新");
  const four = await openTab();
  assert.equal((await four.strayDraft(["left"])).draft.markdown, "較舊");
});
test("two tabs opened at once do not both get it", async () => {
  const gone = await openTab();
  gone.keepDraft(["race"], { markdown: "一份", base: "", version: null });
  gone.close();
  const [one, two] = [await openTab(), await openTab()];
  const found = await Promise.all([
    one.strayDraft(["race"]),
    two.strayDraft(["race"]),
  ]);
  assert.equal(found.filter(Boolean).length, 1);
});
test("without browser locks it is only offered as a copy", async () => {
  const note = server();
  const one = await openTab({ locks: false });
  const first = one.editor();
  first.start(note.target("plain"), note.now);
  first.change("甲");
  const two = await openTab({ locks: false });
  const second = two.editor();
  const offered = await second.restore(note.target("plain"), note.now);
  assert.equal(offered.markdown, "甲");
  assert.equal(second.state.open, null);
  assert.equal(one.keptDraft(["plain"]).markdown, "甲");
  second.accept(note.target("plain"), note.now, offered);
  second.discard();
  assert.equal(one.keptDraft(["plain"]).markdown, "甲");
  second.accept(note.target("plain"), note.now, offered);
  assert.equal(await second.save(), "saved");
  assert.equal(one.keptDraft(["plain"]), null);
});
test("saving a copy leaves an original that was typed on since", async () => {
  const note = server();
  const one = await openTab({ locks: false });
  const first = one.editor();
  first.start(note.target("since"), note.now);
  first.change("甲");
  const two = await openTab({ locks: false });
  const second = two.editor();
  const offered = await second.restore(note.target("since"), note.now);
  await settle();
  first.change("甲乙");
  second.accept(note.target("since"), note.now, offered);
  await second.save();
  assert.equal(one.keptDraft(["since"]).markdown, "甲乙");
  assert.equal(await first.save(), "conflict");
});
test("an open tab stores its text again when a changed copy of it was saved", async () => {
  const note = server();
  const one = await openTab({ locks: false });
  const first = one.editor();
  first.start(note.target("open"), note.now);
  first.change("甲的原稿");
  const two = await openTab({ locks: false });
  const second = two.editor();
  const offered = await second.restore(note.target("open"), note.now);
  second.accept(note.target("open"), note.now, offered);
  second.change("乙改過的");
  assert.equal(await second.save(), "saved");
  first.keepAgain(); // what the browser's storage event does
  assert.equal(one.keptDraft(["open"]).markdown, "甲的原稿");
  assert.equal(await first.save(), "conflict");
  // Nothing typed, nothing stored.
  second.keepAgain();
  assert.equal(two.keptDraft(["open"]), null);
});
test("text whose place is gone moves to a new one", async () => {
  const { editor, keptDraft, keepDraft, draftsUnder } = await openTab();
  const note = server();
  const session = editor();
  keepDraft(["book", "uid", 4], { markdown: "第四節", base: "舊", version: "v1" });
  keepDraft(["book", "uid-2", 9], { markdown: "別本", base: "", version: null });
  assert.deepEqual(draftsUnder(["book", "uid"]), ["4"]);
  note.now = null;
  await session.restore(note.target("book", "uid", 4), { markdown: "", version: null });
  assert.equal(session.move(note.target("book", "uid", 3)), true);
  assert.deepEqual(draftsUnder(["book", "uid"]), ["3"]);
  assert.equal(await session.save(), "saved");
  assert.equal(note.now.markdown, "第四節");
  assert.deepEqual(draftsUnder(["book", "uid"]), []);
  // The same number can be free again: then only what it was written on is forgotten.
  note.now = null;
  session.start(note.target("book", "uid", 3), { markdown: "舊的", version: "v7" });
  session.change("改過的");
  assert.equal(session.move(note.target("book", "uid", 3)), true);
  assert.equal(keptDraft(["book", "uid", 3]).version, null);
  assert.equal(await session.save(), "saved");
  // Never over other unsaved text.
  session.start(note.target("book", "uid", 5), { markdown: "", version: null });
  session.change("第五節");
  keepDraft(["book", "uid", 3], { markdown: "先來的", base: "", version: null });
  assert.equal(session.move(note.target("book", "uid", 3)), false);
  assert.equal(keptDraft(["book", "uid", 3]).markdown, "先來的");
  assert.equal(keptDraft(["book", "uid", 5]).markdown, "第五節");
});
test("a copy never replaces what is being typed", async () => {
  const { editor } = await openTab();
  const note = server();
  const session = editor();
  session.start(note.target("typing"), note.now);
  session.change("正在打");
  const copy = { markdown: "別的", base: "", version: "v1" };
  assert.equal(session.accept(note.target("typing"), note.now, copy), null);
  assert.equal(typed(session), "正在打");
});
test("another course under the same name has its own drafts", async () => {
  const { keepDraft, keptDraft } = await openTab();
  keepDraft(["note", "uid-1", "l1", 3], { markdown: "x", base: "", version: null });
  assert.equal(keptDraft(["note", "uid-2", "l1", 3]), null);
});
test("an unfinished image is stored as the text it replaced", async () => {
  const { editor, keptDraft, rememberOriginal } = await openTab();
  const { uploadPlaceholder } = await load("assets");
  const note = server("前 選取 $$x$$ 後");
  const session = editor();
  session.start(note.target("image"), note.now);
  const marker = uploadPlaceholder("a.png");
  rememberOriginal(session.originals, marker, "選取 $$x$$");
  let finish;
  const upload = session.track(
    new Promise((resolve) => {
      finish = resolve;
    }),
  );
  session.change(`前 ${marker} 後`);
  // The only change is the image: closing the page now loses nothing that was there before.
  assert.equal(session.state.dirty, true);
  assert.equal(keptDraft(["image"]), null);
  session.change(`前 ${marker} 後，再打`);
  assert.equal(keptDraft(["image"]).markdown, "前 選取 $$x$$ 後，再打");
  // Saving waits for the picture.
  const saving = session.save();
  await settle();
  assert.equal(note.saves, 0);
  session.change("前 ![a](assets/a.png) 後，再打");
  finish();
  await upload;
  assert.equal(await saving, "saved");
  assert.equal(note.now.markdown, "前 ![a](assets/a.png) 後，再打");
});
test("images put over one another all give back the first text", async () => {
  const { rememberOriginal, withoutUploads } = await openTab();
  const { uploadPlaceholder } = await load("assets");
  const [one, two, three] = ["1", "2", "3"].map((n) =>
    uploadPlaceholder(`${n}.png`),
  );
  const originals = new Map();
  rememberOriginal(originals, one, "第一行 $$x$$");
  rememberOriginal(originals, two, `前 ${one}`);
  rememberOriginal(originals, three, `${two} 後 ${two}`);
  assert.equal(
    withoutUploads(`${three}！`, originals),
    "前 第一行 $$x$$ 後 前 第一行 $$x$$！",
  );
  assert.equal(originals.get(two), "前 第一行 $$x$$");
});
test("a placeholder that never became an image is not saved", async () => {
  const { editor } = await openTab();
  const { uploadPlaceholder } = await load("assets");
  const note = server();
  const session = editor();
  session.start(note.target("stuck"), note.now);
  session.change(uploadPlaceholder("a.png"));
  assert.equal(await session.save(), "image");
  assert.equal(note.saves, 0);
});
test("what is typed while saving stays, on top of what was saved", async () => {
  const { editor, keptDraft } = await openTab();
  const note = server();
  const session = editor();
  session.start(note.target("during"), note.now);
  session.change("一");
  let go;
  note.wait = new Promise((resolve) => {
    go = resolve;
  });
  const saving = session.save();
  await settle();
  session.change("一二");
  go();
  assert.equal(await saving, "saved");
  assert.equal(session.state.dirty, true);
  assert.equal(keptDraft(["during"]).version, "v2");
  assert.equal(await session.save(), "saved");
  assert.equal(note.now.markdown, "一二");
});
test("leaving while it is being saved cleans up after the save, and keeps the text if it fails", async () => {
  const { editor, keptDraft } = await openTab();
  const note = server();
  const session = editor();
  for (const fails of [false, true]) {
    let end;
    note.wait = new Promise((resolve, reject) => {
      end = fails ? () => reject(new Error("offline")) : resolve;
    });
    session.start(note.target("bye"), note.now);
    session.change(`離開${fails}`);
    const saving = session.save();
    await settle();
    session.leave();
    end();
    if (fails) {
      await assert.rejects(saving, /offline/);
      assert.equal(keptDraft(["bye"]).markdown, "離開true");
    } else {
      assert.equal(await saving, "saved");
      assert.equal(keptDraft(["bye"]), null);
    }
    assert.equal(session.state.saving, false);
  }
});

/** An editor whose save was just refused. */
async function refused(name, theirs = "他們的") {
  const tab = await openTab();
  const note = server();
  const session = tab.editor();
  session.start(note.target(name), note.now);
  session.change("我的");
  if (theirs === null) note.now = null;
  else note.set(theirs);
  assert.equal(await session.save(), "conflict");
  return { ...tab, note, session };
}
test("keeping mine, both, or deciding later", async () => {
  const mine = await refused("mine");
  mine.session.postpone();
  assert.equal(typed(mine.session), "我的");
  assert.equal(await mine.session.save(), "conflict");
  mine.session.keepMine();
  assert.equal(await mine.session.save(), "saved");
  assert.equal(mine.note.now.markdown, "我的");
  const both = await refused("both");
  both.session.keepMine("另一版");
  assert.equal(typed(both.session), "我的\n\n---\n\n## 另一版\n\n他們的");
  assert.equal(both.keptDraft(["both"]).version, "v2");
  assert.equal(await both.session.save(), "saved");
  const deleted = await refused("deleted", null);
  assert.equal(deleted.session.state.conflict, null);
  deleted.session.keepMine();
  assert.equal(await deleted.session.save(), "saved");
});
test("given-up text comes back while nothing newer is there", async () => {
  const { session, keptDraft, note } = await refused("undo");
  const given = session.takeTheirs();
  assert.equal(session.state.open, null);
  assert.equal(note.shown.markdown, "他們的");
  assert.equal(keptDraft(["undo"]), null);
  // Opened again without typing: nothing is lost by bringing it back.
  session.start(note.target("undo"), note.now);
  assert.equal(session.bringBack(given), "open");
  assert.equal(typed(session), "我的");
  session.discard();
  // Closed: stored, and the page opens it.
  assert.equal(session.bringBack(given), "kept");
  assert.equal(
    await session.restore(note.target("undo"), note.now),
    "restored",
  );
  assert.equal(await session.save(), "saved");
  assert.equal(note.now.markdown, "我的");
});
test("given-up text never replaces something newer", async () => {
  const { session, keptDraft, note } = await refused("newer");
  const given = session.takeTheirs();
  let offered = true;
  session.withdraw.givenUp = () => {
    offered = false;
  };
  session.start(note.target("newer"), note.now);
  assert.equal(offered, true);
  session.change("更新的");
  assert.equal(offered, false);
  assert.equal(session.bringBack(given), "newer");
  assert.equal(typed(session), "更新的");
  // The same after moving to another page with the newer text left behind.
  session.leave();
  assert.equal(session.bringBack(given), "newer");
  assert.equal(keptDraft(["newer"]).markdown, "更新的");
});
test("starting to edit brings back what this tab still has", async () => {
  const { editor, keepDraft } = await openTab();
  const note = server();
  const session = editor();
  keepDraft(["again"], { markdown: "留著的", base: "舊", version: "v1" });
  assert.equal(session.start(note.target("again"), note.now), "restored");
  assert.equal(typed(session), "留著的");
});
test("an offered copy goes when its page is left", async () => {
  const { editor } = await openTab();
  const session = editor();
  let offered = true;
  session.withdraw.copy = () => {
    offered = false;
  };
  session.leave();
  assert.equal(offered, false);
});
test("says so when the browser cannot store it, and leaves the original", async () => {
  const gone = await openTab();
  gone.keepDraft(["full"], { markdown: "甲", base: "", version: null });
  gone.close();
  const { editor, strayDraft, keptDraft } = await openTab();
  const note = server();
  const session = editor();
  session.start(note.target("full2"), note.now);
  full = true;
  session.change("大");
  assert.equal(session.state.unkept, true);
  const found = await strayDraft(["full"]);
  full = false;
  assert.equal(found.draft.markdown, "甲");
  assert.equal(keptDraft(["full"]), null);
  assert.equal((await strayDraft(["full"])).draft.markdown, "甲");
  session.change("大大");
  assert.equal(session.state.unkept, false);
});
