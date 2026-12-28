import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import test from "node:test";
import { defaultKeymap, history, indentLess, indentMore } from "@codemirror/commands";
import { markdown, markdownKeymap, pasteURLAsLink } from "@codemirror/lang-markdown";
import { ensureSyntaxTree } from "@codemirror/language";
import { EditorSelection, EditorState } from "@codemirror/state";
import { load } from "./load-ts.mjs";

const { wrap } = await load("wrap");

// What the keys of the note editor do, which the desktop editor goes by
// (crates/marginalia-core/tests/editor_keys.rs). █ is the cursor, ░ the other end of a selection.
// A case with a fourth text is one the desktop answers differently on purpose, with that.
const ANSWERS = new URL("../../../crates/marginalia-core/tests/editor_keys.json", import.meta.url);

const named = (key) => defaultKeymap.find((binding) => binding.key === key);
/** The clipboard's text, which the editor writes as it is unless its own handler makes a link of it. */
const paste = (text) => (view) => {
  const event = { clipboardData: { getData: () => text } };
  if (!pasteURLAsLink.domEventHandlers.paste(event, view))
    view.dispatch(view.state.replaceSelection(text));
  return true;
};
const commands = (key) => {
  if (key === "Mod-b") return [(view) => wrap(view, "**", "粗體")];
  if (key === "Mod-Shift-h") return [(view) => wrap(view, "==", "重點")];
  if (key.startsWith("Paste ")) return [paste(key.slice("Paste ".length))];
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
    focus() {},
    // Deleting lines asks where the line below is on the page; here every line is one row.
    moveVertically({ head }) {
      const { doc } = state;
      const line = doc.lineAt(head);
      if (line.number === doc.lines) return EditorSelection.cursor(doc.length);
      const next = doc.line(line.number + 1);
      return EditorSelection.cursor(next.from + Math.min(head - line.from, next.length));
    },
    dispatch: (step) => {
      state = (step.state ? step : state.update(step)).state;
      ensureSyntaxTree(state, state.doc.length, 5000);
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
    assert.equal(press(key, before), after, `${key} on ${JSON.stringify(before)}`);
  }
});
