import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import test from "node:test";
import { defaultKeymap, history, indentLess, indentMore } from "@codemirror/commands";
import { markdown, markdownKeymap } from "@codemirror/lang-markdown";
import { ensureSyntaxTree } from "@codemirror/language";
import { EditorState } from "@codemirror/state";

// What the keys of the note editor do, which the desktop editor goes by
// (crates/marginalia-core/tests/editor_keys.rs). █ is the cursor, ░ the other end of a selection.
const ANSWERS = new URL("../../../crates/marginalia-core/tests/editor_keys.json", import.meta.url);

const named = (key) => defaultKeymap.find((binding) => binding.key === key);
const commands = (key) => {
  if (key === "Tab") return [indentMore];
  if (key === "Shift-Tab") return [indentLess];
  if (key === "Shift-Enter") return [named("Enter").shift];
  const markup = markdownKeymap.find((binding) => binding.key === key);
  return [markup?.run, named(key)?.run].filter(Boolean);
};

export function press(key, marked) {
  const head = marked.replace("░", "").indexOf("█");
  const other = marked.replace("█", "").indexOf("░");
  let state = EditorState.create({
    doc: marked.replace(/[█░]/g, ""),
    selection: { anchor: other < 0 ? head : other, head },
    extensions: [history(), markdown()],
  });
  ensureSyntaxTree(state, state.doc.length, 5000);
  const view = {
    get state() {
      return state;
    },
    dispatch: (step) => {
      state = (step.state ? step : state.update(step)).state;
    },
  };
  commands(key).some((run) => run(view));
  const text = state.doc.toString();
  const { from, to, empty, anchor } = state.selection.main;
  const [first, last] = empty ? ["", "█"] : anchor === from ? ["░", "█"] : ["█", "░"];
  return text.slice(0, from) + first + text.slice(from, to) + last + text.slice(to);
}

test("the editor's keys do what the desktop editor copies", async () => {
  for (const [key, before, after] of JSON.parse(await readFile(ANSWERS, "utf8"))) {
    // Ours, or in need of a page that is laid out.
    if (["Mod-b", "Mod-Shift-h", "Shift-Mod-k"].includes(key)) continue;
    assert.equal(press(key, before), after, `${key} on ${JSON.stringify(before)}`);
  }
});
