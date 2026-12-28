import assert from "node:assert/strict";
import test from "node:test";
import { history, isolateHistory, redo, redoDepth, undo } from "@codemirror/commands";
import { EditorState } from "@codemirror/state";
import { load } from "./load-ts.mjs";

const { filled } = await load("../components/notes/upload-placeholders");
const MARKER = "![圖片上傳中…](a1)";
const IMAGE = "![圖](assets/a.png)";

class Editor {
  constructor(doc) {
    this.state = EditorState.create({ doc, extensions: [history()] });
  }
  get text() {
    return this.state.doc.toString();
  }
  change(from, to, insert) {
    this.state = this.state.update({
      changes: { from, to, insert },
      selection: { anchor: from + insert.length },
      annotations: isolateHistory.of("full"),
    }).state;
    return this;
  }
  type(insert, at = this.state.doc.length) {
    return this.change(at, at, insert);
  }
  run(command) {
    const done = command({ state: this.state, dispatch: (step) => { this.state = step.state; } });
    return done ? this.text : null;
  }
  fill(text = IMAGE) {
    this.state = filled(this.state, MARKER, text).state;
    return this;
  }
}

test("text typed while an image uploads keeps its own undo steps", () => {
  const editor = new Editor("標題").type(MARKER).type("甲").type("乙", 0).type("丙").fill();
  const steps = [`標題${IMAGE}`, `標題${IMAGE}甲`, `乙標題${IMAGE}甲`, `乙標題${IMAGE}甲丙`];
  assert.equal(editor.text, steps[3]);
  assert.deepEqual([1, 2, 3, 4, 5].map(() => editor.run(undo)), [steps[2], steps[1], steps[0], "標題", null]);
  assert.deepEqual([1, 2, 3, 4, 5].map(() => editor.run(redo)), [...steps, null]);
});

test("the image goes back to the text it replaced, and what was undone can still be redone", () => {
  const editor = new Editor("甲乙丙").change(1, 2, MARKER).type("一").type("二");
  editor.run(undo);
  editor.fill();
  assert.equal(editor.text, `甲${IMAGE}丙一`);
  assert.equal(editor.run(redo), `甲${IMAGE}丙一二`);
  assert.deepEqual([1, 2, 3].map(() => editor.run(undo)), [`甲${IMAGE}丙一`, `甲${IMAGE}丙`, "甲乙丙"]);
});

test("a placeholder that redo brings back is filled without losing the other steps", () => {
  const editor = new Editor("標題").type(MARKER).type("甲");
  editor.run(undo);
  editor.run(undo);
  editor.run(redo);
  editor.fill();
  assert.equal(editor.text, `標題${IMAGE}`);
  assert.equal(redoDepth(editor.state), 1);
  assert.equal(editor.run(redo), `標題${IMAGE}甲`);
});

test("a deleted or moved placeholder comes back as the image", () => {
  const editor = new Editor("標題").type(MARKER).change(2, 2 + MARKER.length, "").type(MARKER, 0).fill();
  assert.equal(editor.text, `${IMAGE}標題`);
  assert.equal(editor.run(undo), "標題");
  editor.run(undo);
  assert.equal(editor.fill().text, `標題${IMAGE}`);
  assert.equal(editor.run(undo), "標題");
  assert.equal(editor.run(redo), `標題${IMAGE}`);
  assert.equal(editor.run(redo), "標題");
  assert.equal(editor.run(redo), `${IMAGE}標題`);
});

test("a failed upload leaves no empty undo step", () => {
  const editor = new Editor("甲乙").type("丙").change(1, 2, MARKER).type("丁").fill("乙");
  assert.equal(editor.text, "甲乙丙丁");
  assert.deepEqual([1, 2, 3].map(() => editor.run(undo)), ["甲乙丙", "甲乙", null]);
});
