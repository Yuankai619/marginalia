import assert from "node:assert/strict";
import test from "node:test";
import { load } from "./load-ts.mjs";

const { slideName, slideTitle } = await load("slide-title");

test("a page number standing in for a title is not said twice", () => {
  const untitled = { index: 3, title: "第 3 頁" };
  assert.equal(slideTitle(untitled), "");
  assert.equal(slideName(untitled), "第 3 頁");
  assert.equal(slideName({ index: 3, title: "" }), "第 3 頁");
  assert.equal(slideName({ index: 3, title: "排程" }), "第 3 頁 排程");
  // Text that happens to mention another page is a title.
  assert.equal(slideTitle({ index: 3, title: "第 4 頁" }), "第 4 頁");
});
