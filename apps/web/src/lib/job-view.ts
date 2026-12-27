// What a background job looks like to the reader. Pure, so the wording and the list rules are unit-tested.
import type { Job, JobRequest } from "./types";

export const jobFinished = (job: Job) =>
  ["done", "failed", "cancelled"].includes(job.state);

/** Newest first; a job already in the list is replaced in place. */
export const mergeJob = (jobs: Job[], next: Job) =>
  jobs.some((job) => job.id === next.id)
    ? jobs.map((job) => (job.id === next.id ? next : job))
    : [next, ...jobs];

export type Phase = {
  id: string;
  label: string;
  state: "done" | "running" | "failed" | "waiting";
};

// The pipeline reports one overall fraction and a message that starts with the step (server pipeline.py).
const STEPS = [
  { id: "scan", prefix: "掃描教材", label: "整理檔案", from: 0 },
  { id: "render", prefix: "轉出投影片", label: "轉換投影片", from: 0.05 },
  { id: "align", prefix: "對齊影片", label: "比對錄影", from: 0.35 },
  { id: "transcribe", prefix: "轉錄影片", label: "語音轉文字", from: 0.6 },
  { id: "generate", prefix: "產生筆記", label: "寫筆記", from: 0.85 },
];

/** The steps of a note-writing job, and where it is now. Other kinds of job have a single step: no list. */
export function jobPhases(job: Job): Phase[] {
  if (job.kind !== "pipeline") return [];
  const review = job.params?.options?.review === true;
  const steps = [
    ...STEPS.map((step) => ({ ...step, from: step.from * (review ? 0.8 : 1) })),
    ...(review
      ? [{ id: "review", prefix: "檢查筆記", label: "檢查筆記", from: 0.8 }]
      : []),
  ];
  const named = steps.findIndex((step) => job.message.startsWith(step.prefix));
  const current =
    named >= 0 ? named : steps.findLastIndex((s) => job.progress >= s.from);
  return steps.map(({ id, label }, index) => ({
    id,
    label,
    state:
      job.state === "done" || index < current
        ? "done"
        : index > current || job.state === "queued"
          ? "waiting"
          : jobFinished(job)
            ? "failed"
            : "running",
  }));
}

/** The part of the message after the step name, e.g. 「第一週：投影片 3/8」. */
export function jobDetail(job: Job) {
  if (job.state === "queued") return "排隊中，前一個工作完成後就會開始";
  const step = STEPS.find((item) => job.message.startsWith(item.prefix));
  const detail = job.message
    .slice(step?.prefix.length ?? 0)
    .replace(/^檢查筆記：/, "")
    .replace(/^：/, "")
    .replaceAll("審稿", "檢查");
  // Between two steps the server says only 「完成」, which beside a moving bar reads as if the job were over.
  return detail === "完成" ? "準備下一步" : detail;
}

const NAMES: Record<string, string> = {
  pipeline: "產生筆記",
  render: "轉換投影片",
  generate: "寫筆記",
  review: "檢查筆記",
  exam: "產生講義與模擬考",
  export: "匯出網站",
  recording: "處理錄製",
};
/** Whether asking for the same job again is enough. An export has to be confirmed again, a recording is retried from
 * its own page, and kinds this page does not know bring their own way. */
export const jobRetryable = (job: Job) =>
  job.kind in NAMES && !["export", "recording"].includes(job.kind);
/** The request that repeats a job. */
export function jobRequest(job: Job): JobRequest {
  const { decks, videos, slides, options } = job.params ?? {};
  return {
    kind: job.kind as JobRequest["kind"],
    ...(decks ? { decks } : {}),
    ...(videos ? { videos } : {}),
    ...(slides ? { slides } : {}),
    options: options ?? {},
  };
}
export const jobName = (job: Job) => NAMES[job.kind] ?? "處理教材";

export function jobTitle(job: Job) {
  const name = jobName(job);
  if (job.state === "done") return `${name}完成`;
  if (job.state === "failed") return `${name}沒有完成`;
  if (job.state === "cancelled") return `已取消${name}`;
  return `正在${name}`;
}

/** 「已跑 3 分鐘」 since the job started, so a long run shows that time is passing. */
export function elapsed(job: Job, now: number) {
  const start = Date.parse(job.startedAt ?? "");
  if (!Number.isFinite(start)) return "";
  const minutes = Math.floor((now - start) / 60_000);
  if (minutes < 1) return "";
  return minutes < 60
    ? `已跑 ${minutes} 分鐘`
    : `已跑 ${Math.floor(minutes / 60)} 小時 ${minutes % 60} 分鐘`;
}
