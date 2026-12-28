import assert from "node:assert/strict";
import test from "node:test";
import { load } from "./load-ts.mjs";

const { hasSavedAnswer } = await load("chat");

test("repeating a question does not mistake the first answer for the second", () => {
  const turn = [{ role: "user", content: "繼續" }, { role: "assistant", content: "水蒸氣" }];
  const question = { text: "繼續", messageCount: turn.length };
  assert.equal(hasSavedAnswer(turn, question), false);
  // A full answer was saved but the client missed the final event.
  assert.equal(hasSavedAnswer([...turn, ...turn], question), true);
  assert.equal(hasSavedAnswer([...turn, ...turn], { ...question, text: "為什麼？" }), false);
  assert.equal(hasSavedAnswer(turn, { text: "繼續" }), false);
});
