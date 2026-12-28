// The web app's data layer, answered from memory. Replaces apps/web/src/lib/data.ts; nothing leaves the page.
import {
  adapter,
  ConflictError,
  type DataAdapter,
  emptyNote,
  type Saved,
} from "@/lib/adapter";
import { siteUrl } from "@/lib/assets";
import type { Attempt, Grading } from "@/lib/exam-types";
import type { ChatEvent, CourseDetail, Note } from "@/lib/types";
import {
  asks,
  COURSE,
  checks,
  DECKS,
  EXAM,
  handout,
  interviewReply,
  pages,
  questions,
  ranges,
  transcript,
  VIDEO,
} from "./course";
import { recordings } from "./recordings";

const DAY = "2026-10-14T10:00:00+08:00";
const limited = () =>
  Promise.reject(new Error("示範裡不能用這個功能。安裝後就可以操作。"));
const wait = (ms: number, signal?: AbortSignal) =>
  new Promise<void>((resolve, reject) => {
    const timer = setTimeout(resolve, ms);
    signal?.addEventListener("abort", () => {
      clearTimeout(timer);
      reject(signal.reason);
    });
  });

const notes = new Map<string, Saved>();
let saves = 0;
/** Forgets what was typed into the demo. */
export function resetData() {
  notes.clear();
  saves = 0;
}

const file = (path: string) => siteUrl(`files/${COURSE}/${path}`);
const three = (index: number) => String(index).padStart(3, "0");
const picture = (deck: string, index: number) =>
  file(`generated/decks/${deck}/slides/${three(index)}.webp`);
const page = (deck: string, index: number) =>
  DECKS.find((item) => item.id === deck)?.pages[index - 1];

function note(deck: string, index: number): Note {
  const saved = notes.get(`${deck}/${index}`);
  if (saved) return { ...saved, review: null };
  const found = page(deck, index);
  if (!found) return emptyNote();
  return {
    markdown: found.note,
    meta: { status: "reviewed", updatedAt: DAY },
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
        kind: "audio",
        source: "materials/meeting.mp3",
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

/** Points for each rubric line the answer covers; every sentence below was written beforehand. */
function grade(text: string, id: string, n: number): Grading {
  const missing = checks
    .filter((check) => !check.found.test(text))
    .map((check) => check.missing);
  const score = (checks.length - missing.length) * 2;
  const shadow = text.match(/[^，。\n]*(影子|地球擋|被地球)[^，。\n]*/)?.[0];
  return {
    id: `${id}-${n}`,
    answer: text,
    score,
    maxScore: 6,
    verdict: score === 6 ? "correct" : score ? "partial" : "incorrect",
    summary:
      score === 6
        ? "三個要點都寫到了，因果也講得清楚。"
        : score
          ? "方向對了，還有要點沒寫到。考試時會少拿幾分。"
          : "還沒回答到題目問的原因。先回去看第 3 頁，再改寫一次。",
    issues: shadow
      ? [
          {
            quote: shadow,
            problem: "這是月食的原因。月相和地球的影子無關。",
            fix: "改成「我們看到亮面的角度在變」。",
          },
        ]
      : [],
    missing,
    createdAt: new Date().toISOString(),
  };
}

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
            image: picture(id, i + 1),
            thumb: picture(id, i + 1),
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
  updateCourse: limited,
  deleteCourse: limited,
  renameMaterial: limited,
  deleteMaterial: limited,
  upload: limited,
  uploadAsset: limited,
  scan: limited,
  createJob: limited,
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
  exportInfo: async () => ({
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
  }),
  accounts: async () => [
    {
      id: "claude",
      provider: "claude",
      label: "Claude Code",
      loggedIn: true,
      models: [
        { id: "sonnet", label: "Sonnet" },
        { id: "opus", label: "Opus" },
      ],
      efforts: ["low", "medium", "high"],
    },
  ],
  chats: async () => [],
  chat: async (request, onEvent: (event: ChatEvent) => void, signal) => {
    onEvent({ type: "start", chatId: request.chatId ?? "demo" });
    await wait(500, signal);
    onEvent({
      type: "tool",
      title: "Read",
      detail: `${three(request.context.slide)}.md`,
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
        score: grading.score,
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
