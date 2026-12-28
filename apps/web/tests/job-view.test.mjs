import assert from "node:assert/strict";
import test from "node:test";
import { load } from "./load-ts.mjs";

const { elapsed, jobDetail, jobPhases, jobTitle, mergeJob } =
  await load("job-view");
const job = (value) => ({
  id: "a",
  course: "c",
  kind: "pipeline",
  state: "running",
  progress: 0.5,
  message: "",
  steps: [],
  ...value,
});
const states = (value) => jobPhases(job(value)).map((phase) => phase.state);

test("the step comes from the message, not from the fraction", () => {
  assert.deepEqual(
    states({ progress: 0.5, message: "轉錄影片：第一週：轉錄中" }),
    ["done", "done", "done", "running", "waiting"],
  );
});
test("without a known message the fraction decides", () => {
  assert.deepEqual(states({ progress: 0.4, message: "執行中" }), [
    "done",
    "done",
    "running",
    "waiting",
    "waiting",
  ]);
});
test("a check at the end adds a step", () => {
  const phases = jobPhases(
    job({
      message: "檢查筆記：第一週：審稿 1/3",
      params: { options: { review: true } },
    }),
  );
  assert.equal(phases.at(-1).label, "檢查筆記");
  assert.equal(phases.at(-1).state, "running");
});
test("a stopped job marks where it stopped; other kinds have no steps", () => {
  assert.equal(
    states({ state: "failed", progress: 0.9, message: "執行失敗" }).at(-1),
    "failed",
  );
  assert(states({ state: "done" }).every((state) => state === "done"));
  assert.deepEqual(jobPhases(job({ kind: "exam" })), []);
});
test("detail drops the step name and internal wording", () => {
  assert.equal(
    jobDetail(job({ message: "產生筆記：第一週：產生筆記 3/8" })),
    "第一週：產生筆記 3/8",
  );
  assert.equal(
    jobDetail(job({ message: "檢查筆記：第一週：審稿 1/3" })),
    "第一週：檢查 1/3",
  );
  assert.equal(jobDetail(job({ message: "轉出投影片：完成" })), "準備下一步");
  assert.match(jobDetail(job({ state: "queued" })), /排隊/);
});
test("titles say what happened", () => {
  assert.equal(jobTitle(job({ state: "failed" })), "產生筆記沒有完成");
  assert.equal(jobTitle(job({ kind: "export" })), "正在匯出網站");
});
test("elapsed time", () => {
  const startedAt = "2026-12-28T00:00:00Z";
  const at = (minutes) => Date.parse(startedAt) + minutes * 60_000;
  assert.equal(elapsed(job({ startedAt }), at(0.5)), "");
  assert.equal(elapsed(job({ startedAt }), at(12)), "已跑 12 分鐘");
  assert.equal(elapsed(job({ startedAt }), at(125)), "已跑 2 小時 5 分鐘");
  assert.equal(elapsed(job({}), at(5)), "");
});
test("an update replaces its job; a new one goes first", () => {
  const list = [job({ id: "a" }), job({ id: "b" })];
  assert.equal(mergeJob(list, job({ id: "b", state: "done" }))[1].state, "done");
  assert.equal(mergeJob(list, job({ id: "c" }))[0].id, "c");
});
