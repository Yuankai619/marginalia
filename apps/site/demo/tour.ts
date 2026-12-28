// What the demo does on its own, and the states the landing page can open it in. A tour presses the app's real
// buttons; it stops for good the moment someone touches the demo.
import { asks, COURSE, EXAM, people, sampleAnswer } from "./course";
import { addRecording, editSpeaker } from "./recordings";
import { address } from "./router";
import { reveal, storage } from "./setup";

export class Stopped extends Error {}

export type Actor = ReturnType<typeof actor>;

/** Finds, points at and presses things in the app, a step at a time. */
export function actor(signal: { stopped: boolean }, hand: HTMLElement) {
  /** While the demo is held (setup.ts), so is this. */
  const wait = async (ms: number) => {
    for (let left = ms; left > 0; left -= 50) {
      await new Promise((resolve) => setTimeout(resolve, Math.min(left, 50)));
      if (signal.stopped) throw new Stopped();
    }
  };
  /** The visible element matching `selector` whose text or label contains `name`. */
  const find = async (selector: string, name = "") => {
    for (let i = 0; i < 400; i++) {
      const found = visible(selector, name);
      if (found) return found;
      await wait(50);
    }
    throw new Error(`Nothing to show: ${selector} ${name}`);
  };
  const point = async (node: HTMLElement) => {
    reveal(node, { block: "nearest" });
    const { left, top, width, height } = node.getBoundingClientRect();
    hand.hidden = false;
    hand.style.transform = `translate(${left + Math.min(width / 2, 90)}px, ${top + height / 2}px)`;
    await wait(850);
  };
  /** Waits until it can be seen in the browser's window, not only in here. */
  const seen = async (selector: string, name?: string) => {
    const node = await find(selector, name);
    reveal(node, { block: "nearest" });
    let inView = false;
    const observer = new IntersectionObserver(
      ([entry]) => {
        inView = entry.intersectionRatio >= 0.9;
      },
      { threshold: 0.9 },
    );
    observer.observe(node);
    try {
      while (!inView) await wait(100);
    } finally {
      observer.disconnect();
    }
  };
  const press = async (selector: string, name?: string) => {
    const node = await find(selector, name);
    await point(node);
    hand.toggleAttribute("data-press", true);
    await wait(140);
    hand.toggleAttribute("data-press", false);
    node.click();
    await wait(250);
  };
  const type = async (selector: string, text: string, size = 1) => {
    const field = (await find(selector)) as HTMLInputElement;
    await point(field);
    for (let i = size; i < text.length + size; i += size) {
      fill(field, text.slice(0, i));
      await wait(55);
    }
  };
  const show = async (selector: string, name: string, ms: number) => {
    reveal(await find(selector, name), { block: "center" });
    hand.hidden = true;
    await wait(ms);
  };
  return { wait, find, seen, press, type, show };
}

export const visible = (selector: string, name = "") =>
  [...document.querySelectorAll<HTMLElement>(selector)].find(
    (node) =>
      node.checkVisibility() &&
      `${node.getAttribute("aria-label") ?? ""} ${node.textContent}`.includes(
        name,
      ),
  );

/** Types into a React field. */
export function fill(
  field: HTMLInputElement | HTMLTextAreaElement,
  text: string,
) {
  const { set } = Object.getOwnPropertyDescriptor(
    Object.getPrototypeOf(field),
    "value",
  ) as { set: (value: string) => void };
  set.call(field, text);
  field.dispatchEvent(new Event("input", { bubbles: true }));
}

const narrow = () => innerWidth < 768;
export const panes = (slides: boolean, notes: boolean, agent: boolean) => {
  storage.setItem("marginalia:panes", JSON.stringify({ slides, notes, agent }));
  if (innerWidth >= 1200)
    storage.setItem(
      "marginalia:note-width",
      String(Math.round(innerWidth / 2)),
    );
};
const recorded = (named: boolean) => {
  const item = addRecording();
  item.state = "ready";
  if (named)
    item.voices.forEach((voice, i) => {
      editSpeaker(item.id, `s${i + 1}`, {
        name: people[voice].name,
        enroll: true,
      });
    });
  return `/record/${item.id}`;
};
export const reader = (page: number, deck = "moon") =>
  `/c/${COURSE}/d/${deck}/${page}`;

export type Scene = {
  /** Sets the stage and says which page to open. */
  open: () => string;
  /** Goes on from there, quickly and without a pointer. */
  prepare?: (find: Actor["find"]) => Promise<void>;
  /** What has to be on screen before anyone can use it: a selector and a text. */
  ready: [selector: string, name?: string];
  /** Starts at the `ready` element. */
  tour?: (act: Actor, say: (step: string) => void) => Promise<void>;
};

const exam = (tab: string) => `/c/${COURSE}/exam/${EXAM}/${tab}`;

export const scenes: Record<string, Scene> = {
  read: {
    open: () => {
      panes(true, true, false);
      return reader(3);
    },
    ready: ["button.timestamp", "02:16"],
    tour: async ({ wait, press }, say) => {
      say("read-time");
      await wait(2600);
      await press("button.timestamp", "02:16");
      await wait(4200);
      say("read-said");
      await press("[role=tab]", "逐字稿");
      await wait(5200);
      say("read-turn");
      await press("button", "關閉播放器");
      await press("button", "下一頁");
      await press("[role=tab]", "筆記");
      await wait(2600);
      await press("button.timestamp", "03:50");
      await wait(4200);
      await press("button", "關閉播放器");
    },
  },
  record: {
    open: () => "/record",
    ready: ["button:enabled", "測試麥克風"],
    tour: async ({ wait, press, type, show, find }, say) => {
      say("record-start");
      await wait(1200);
      await press("button", "測試麥克風");
      await wait(1500);
      await press("button", "開始錄製");
      await wait(4500);
      await press("button", "停止並儲存");
      say("record-split");
      await show("h2", "逐字稿", 3000);
      say("record-name");
      await press("button", "編輯說話者 1");
      await type("[role=dialog] input", people.teacher.name);
      await press("[role=dialog] label", "已取得本人同意");
      await wait(900);
      await press("[role=dialog] button", "儲存");
      await wait(2600);
      say("record-again");
      await press("header a", "錄製");
      await press("button", "測試麥克風");
      await press("button", "開始錄製");
      await wait(2200);
      await press("button", "停止並儲存");
      await find("p", "聲紋自動辨識");
      await show("p", "聲紋自動辨識", 4500);
    },
  },
  tutor: {
    open: () => {
      panes(true, false, true);
      return reader(3);
    },
    prepare: async (find) => {
      if (narrow()) (await find("[role=tab]", "AI 助教")).click();
    },
    ready: ["textarea:enabled"],
    tour: async ({ wait, press, type, find }, say) => {
      say("tutor-ask");
      await wait(900);
      await type("textarea", asks.shadow.question);
      await press("button", "送出");
      await find("p", "完成，");
      say("tutor-cite");
      await wait(1800);
      await press("[role=log] button.timestamp", "02:16");
      await wait(4500);
    },
  },
  exam: {
    open: () => exam("quiz"),
    ready: ["fieldset label", "下弦月"],
    tour: async ({ wait, press, type, show }, say) => {
      say("exam-answer");
      await wait(1000);
      await press("fieldset label", "下弦月");
      await type("textarea", sampleAnswer, 2);
      await press("button", "交卷並對答案");
      say("exam-explain");
      await show("p", "解答與詳解", 4200);
      say("exam-grade");
      await press("button", "請 AI 批改");
      await show("p", "沒寫到的要點", 5000);
    },
  },
  replay: {
    open: () => {
      panes(true, true, false);
      return reader(3);
    },
    prepare: async (find) => {
      (await find("button.timestamp", "02:16")).click();
    },
    ready: ["video"],
  },
  handout: { open: () => exam("handout"), ready: ["h2", "看見多少亮面"] },
  meeting: {
    open: () => "/record",
    prepare: async (find) => {
      (await find("button", "畫面與聲音")).click();
      (await find("button", "分享畫面並測試音訊")).click();
    },
    ready: ["button:enabled", "開始錄製"],
  },
  speakers: {
    open: () => recorded(true),
    prepare: async (find) => {
      const filter = (await find("select")) as HTMLSelectElement;
      filter.value = "s3";
      filter.dispatchEvent(new Event("change", { bubbles: true }));
    },
    ready: ["ol p", "操場補拍"],
  },
  voiceprint: {
    open: () => recorded(false),
    prepare: async (find) => {
      (await find("button", "編輯說話者 1")).click();
    },
    ready: ["[role=dialog] input"],
  },
  library: {
    open: () => {
      recorded(true);
      return "/voiceprints";
    },
    ready: ["button", "刪除聲紋"],
  },
  slides: {
    open: () => {
      panes(true, true, false);
      return reader(1, "telescope");
    },
    ready: ["p", "本頁課堂未講解"],
  },
  export: {
    open: () => `/c/${COURSE}`,
    prepare: async (find) => {
      (await find("button", "課程的更多動作")).click();
      (await find("[role=menuitem]", "匯出網站")).click();
    },
    ready: ["[role=dialog] button:enabled", "開始匯出"],
  },
};

/** The short answer of the mock exam, while it can still be filled in. The paper also comes in English. */
const paper = () =>
  document.querySelector<HTMLTextAreaElement>(
    "textarea[aria-label^='第 2 題']:enabled, textarea[aria-label='Answer to question 2']:enabled",
  );

let left = exam("quiz");
/** The shortcuts next to the mock exam. Each is offered only while it does something. */
export const helpers: Record<
  string,
  { when: () => boolean; run: () => string | undefined }
> = {
  sample: {
    when: () => !!paper(),
    run: () => {
      const field = paper();
      if (field) {
        fill(field, sampleAnswer);
        reveal(field, { block: "center" });
      }
      return undefined;
    },
  },
  quiz: {
    when: () => {
      const there = address().startsWith(exam("quiz"));
      // With the attempt in it, once it is handed in.
      if (there) left = address();
      return !there;
    },
    run: () => left,
  },
  "page-4": {
    when: () => address().startsWith(exam("quiz")),
    run: () => {
      panes(true, true, false);
      return reader(4);
    },
  },
  handout: {
    when: () => address().startsWith(exam("quiz")),
    run: () => exam("handout"),
  },
};
