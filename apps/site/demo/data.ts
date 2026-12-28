// The web app's data layer, answered from memory. Replaces apps/web/src/lib/data.ts; nothing leaves the page.
import {
  adapter,
  ConflictError,
  type DataAdapter,
  emptyNote,
  type Saved,
} from "@/lib/adapter";
import type { Attempt, Grading } from "@/lib/exam-types";
import type {
  ChatEvent,
  CourseDetail,
  Job,
  JobRequest,
  Note,
} from "@/lib/types";
import { slideImage } from "./assets";
import {
  asks,
  COURSE,
  DECKS,
  EXAM,
  editedNote,
  handout,
  interviewReply,
  pages,
  questions,
  ranges,
  sampleAnswer,
  sampleVerdict,
  transcript,
  VIDEO,
} from "./course";
import { mediaFile, recordings } from "./recordings";
import { showExport } from "./toast";

const DAY = "2026-10-14T10:00:00+08:00";
const limited = () => Promise.reject(new Error("示範裡停用，安裝後就可以用。"));
const wait = (ms: number, signal?: AbortSignal) =>
  new Promise<void>((resolve, reject) => {
    const timer = setTimeout(resolve, ms);
    signal?.addEventListener("abort", () => {
      clearTimeout(timer);
      reject(signal.reason);
    });
  });

const notes = new Map<string, Saved>([
  [
    editedNote.key,
    {
      markdown: editedNote.markdown,
      meta: { status: "edited", updatedAt: DAY },
      version: "own",
    },
  ],
]);
let saves = 0;

const page = (deck: string, index: number) =>
  DECKS.find((item) => item.id === deck)?.pages[index - 1];

function note(deck: string, index: number): Note {
  const saved = notes.get(`${deck}/${index}`);
  if (saved) return { ...saved, review: null };
  const found = page(deck, index);
  if (!found) return emptyNote();
  return {
    markdown: found.note,
    // Nobody checked it, and the tab for the checks says so too.
    meta: { status: "generated", updatedAt: DAY },
    review: null,
    version: "first",
  };
}

const course = (): CourseDetail => ({
  info: { id: COURSE, title: "天文學入門", updatedAt: DAY },
  decks: DECKS.map(({ id, title, pages }) => ({
    id,
    title,
    slideCount: pages.length,
    noteCount: pages.length,
    width: 1280,
    height: 720,
    rendered: true,
  })),
  videos: [
    {
      id: VIDEO,
      title: "第三堂課",
      duration: 360,
      transcriptStatus: "done",
      kind: "video",
      source: `materials/${VIDEO}.webm`,
    },
    ...recordings
      .filter((item) => item.state === "ready")
      .map((item) => ({
        id: item.video ?? item.id,
        title: item.title,
        duration: item.duration,
        transcriptStatus: "done",
        kind: item.kind,
        source: mediaFile(item.kind),
      })),
  ],
});

function answer({
  mode,
  message,
  context,
}: Parameters<DataAdapter["chat"]>[0]) {
  const asked = Object.values(asks).find((item) => item.question === message);
  if (asked) return asked.answer;
  const { deck, slide } = context;
  const current = deck === "moon" ? pages[slide - 1] : undefined;
  if (message.startsWith("用這一頁的內容考我") && current)
    return current.interview;
  if (mode === "interview") return interviewReply;
  if (message.startsWith("幫我檢查這一頁的筆記") && current)
    return current.review;
  if (message.startsWith("用白話幫我整理這一頁") && current) return current.qa;
  return "示範只準備了幾題的回答。請開一個新對話，選畫面上列出的問題。安裝後，助教會讀你自己的課程來回答。";
}

/** Only the sample answer was graded, beforehand. For any other there is the rubric to compare it with. */
function grade(text: string, id: string, n: number): Grading {
  const { points = 0, rubric = [] } = questions.find((q) => q.id === id) ?? {};
  const about = {
    id: `${id}-${n}`,
    answer: text,
    maxScore: points,
    issues: [],
    createdAt: new Date().toISOString(),
  };
  if (text.trim() === sampleAnswer)
    return { ...about, verdict: "partial", ...sampleVerdict };
  const list = rubric.map((item, i) => `（${i + 1}）${item.point}`).join("；");
  return {
    ...about,
    // The app has no name for a grading without a result, but it does show one.
    verdict: "pending" as Grading["verdict"],
    score: "－" as unknown as number,
    summary: `示範沒有呼叫模型，所以沒有替你的答案評分。請自己對照這 ${rubric.length} 個要點：${list}。`,
    missing: [],
  };
}

/** What the export window was set to publish, line by line. */
function preview({ options }: JobRequest): Job {
  const without = (options?.exclude ?? {}) as Record<string, unknown>;
  const { contents } = exported();
  const own = `你編輯過的筆記（${contents.editedNotes} 頁）`;
  const exam = `期中考（${handout.length} 節講義、${questions.length} 題）`;
  const optional = [
    ["逐字稿（1 部錄影）", without.transcripts],
    [own, without.edited],
    [exam, (without.exams as string[] | undefined)?.length],
  ] as const;
  showExport(
    [
      `${contents.decks} 份投影片（${contents.slides} 頁）和 ${contents.notes - contents.editedNotes} 頁筆記`,
      "錄影的名稱、日期和對應的頁面，不含錄影檔",
      ...optional.filter(([, out]) => !out).map(([line]) => line),
    ],
    optional.filter(([, out]) => out).map(([line]) => line),
  );
  return { id: "preview" } as Job;
}
const exported = () => ({
  contents: {
    decks: DECKS.length,
    slides: 9,
    notes: 9,
    editedNotes: notes.size,
    speakerNotes: 0,
    transcripts: 1,
    unconverted: [],
    exams: [
      {
        id: EXAM,
        title: "期中考",
        sections: handout.length,
        editedSections: 0,
        questions: questions.length,
        withheld: 0,
      },
    ],
    videos: [{ id: VIDEO, title: "第三堂課" }],
  },
  version: "demo",
  latest: null,
});

const base = adapter();
const answers: DataAdapter["attempt"] = base.attempt;

export const data: DataAdapter = {
  ...base,
  editable: true,
  mode: "local",
  courses: async () => [
    {
      id: COURSE,
      title: "天文學入門",
      deckCount: DECKS.length,
      videoCount: 1,
      updatedAt: DAY,
    },
  ],
  course: async () => course(),
  deck: async (_course, id) => {
    const deck = course().decks.find((item) => item.id === id);
    if (!deck) throw new Error("示範裡沒有這份投影片");
    return {
      deck,
      slides: (DECKS.find((item) => item.id === id)?.pages ?? []).map(
        (item, i) => {
          const { meta } = note(id, i + 1);
          return {
            index: i + 1,
            title: item.title,
            image: slideImage(id, i + 1),
            thumb: slideImage(id, i + 1),
            ranges: ranges(item),
            note: { status: meta.status, updatedAt: DAY },
          };
        },
      ),
    };
  },
  note: async (_course, deck, index) => note(deck, index),
  saveNote: async (_course, deck, index, markdown, version) => {
    const now = note(deck, index);
    if (now.version !== version)
      throw new ConflictError("changed", now as Saved);
    const saved: Saved = {
      markdown,
      meta: { status: "edited", updatedAt: new Date().toISOString() },
      version: `save-${++saves}`,
    };
    notes.set(`${deck}/${index}`, saved);
    return saved;
  },
  transcript: async () => ({ segments: transcript, partial: false }),
  alignment: async () => ({
    videos: { [VIDEO]: {} },
    segments: pages.map((item, i) => ({
      video: VIDEO,
      start: item.range?.[0] ?? 0,
      end: item.range?.[1] ?? 0,
      deck: "moon",
      slide: i + 1,
      score: 0.9,
    })),
  }),
  updateSegment: limited,
  createCourse: limited,
  // The export window saves the addresses of the videos before it starts.
  updateCourse: async (_course, patch) =>
    "title" in patch ? limited() : course(),
  deleteCourse: limited,
  renameMaterial: limited,
  deleteMaterial: limited,
  upload: limited,
  uploadAsset: limited,
  scan: limited,
  createJob: async (_course, request) =>
    request.kind === "export" ? preview(request) : limited(),
  jobs: async () => [],
  cancelJob: limited,
  createExam: limited,
  updateExam: limited,
  deleteExam: limited,
  uploadExamFiles: limited,
  uploadExamText: limited,
  deleteExamUpload: limited,
  uploadExamAsset: limited,
  saveSection: limited,
  restore: limited,
  exportInfo: async () => exported(),
  accounts: async () => [
    {
      id: "claude",
      provider: "claude",
      label: "Claude Code",
      loggedIn: true,
      models: [{ id: "demo", label: "示範" }],
      efforts: [],
    },
  ],
  chats: async () => [],
  chat: async (request, onEvent: (event: ChatEvent) => void, signal) => {
    onEvent({ type: "start", chatId: request.chatId ?? "demo" });
    await wait(500, signal);
    onEvent({
      type: "tool",
      title: "Read",
      detail: `${String(request.context.slide).padStart(3, "0")}.md`,
    });
    await wait(700, signal);
    onEvent({ type: "tool", title: "Read", detail: "transcript.json" });
    await wait(700, signal);
    // Links and marks arrive whole, so half-written markup never shows.
    const parts =
      answer(request).match(
        /\[[^\]]*\]\([^)]*\)|\*\*[^*]+\*\*|==[^=]+==|\n+|[^[*=\n]{1,3}/g,
      ) ?? [];
    for (const delta of parts) {
      onEvent({ type: "text", delta });
      await wait(32, signal);
    }
    onEvent({ type: "done", chatId: request.chatId ?? "demo" });
  },
  conversation: limited,
  exams: async () => [
    {
      id: EXAM,
      title: "期中考",
      updatedAt: DAY,
      sectionCount: handout.length,
      questionCount: questions.length,
    },
  ],
  exam: async () => ({
    exam: {
      id: EXAM,
      title: "期中考",
      scope: { decks: ["moon"], videos: [VIDEO] },
      options: { questionCount: 2, minutes: 10, types: ["choice", "short"] },
    },
    uploads: [],
    handout: handout.map(({ title, sources }, i) => ({
      section: i + 1,
      title,
      sources,
      status: "generated",
      updatedAt: DAY,
    })),
    quiz: { questionCount: questions.length, hash: "demo" },
  }),
  handout: async () =>
    handout.map(({ title, sources, markdown }, i) => ({
      section: i + 1,
      title,
      sources,
      markdown,
      status: "generated",
      updatedAt: DAY,
      version: "first",
    })),
  quiz: async () => ({ hash: "demo", questions }),
  gradeAnswer: async (c, e, id, { question, answer: text }) => {
    await wait(1600);
    const old = await answers(c, e, id);
    const list = old.gradings[question] ?? [];
    const grading = grade(text, question, list.length + 1);
    const results = {
      ...old.results,
      [question]: {
        status: grading.verdict,
        score: Number(grading.score) || null,
        maxScore: grading.maxScore,
      },
    };
    const attempt: Attempt = {
      ...old,
      results,
      score: Object.values(results).reduce((sum, r) => sum + (r.score ?? 0), 0),
      gradings: { ...old.gradings, [question]: [...list, grading] },
    };
    localStorage.setItem(
      `marginalia.exam.${c}.${e}`,
      JSON.stringify([attempt]),
    );
    return { grading, attempt };
  },
};
