// What the demo does on its own, and the states the landing page can open it in. A tour presses the app's real
// buttons; it stops for good the moment someone touches the demo.
import { asks, COURSE, EXAM, people, sampleAnswer } from "./course";
import { addRecording, editSpeaker } from "./recordings";
import { isAway, reveal, storage } from "./setup";

export class Stopped extends Error {}

export type Actor = ReturnType<typeof actor>;

/** Finds, points at and presses things in the app, a step at a time. */
export function actor(
  signal: { stopped: boolean; paused: boolean },
  hand: HTMLElement,
  /** Out of sight, a tour waits. Setting the stage does not. */
  waits = true,
) {
  const wait = async (ms: number) => {
    for (let left = ms; left > 0; ) {
      const step = Math.min(left, 50);
      await new Promise((resolve) => setTimeout(resolve, step));
      if (signal.stopped) throw new Stopped();
      if (!waits || (!signal.paused && !isAway())) left -= step;
    }
  };
  /** The visible element matching `selector` whose text or label contains `name`. */
  const find = async (selector: string, name = "") => {
    for (let i = 0; i < 160; i++) {
      const found = [...document.querySelectorAll<HTMLElement>(selector)].find(
        (node) =>
          node.checkVisibility() &&
          `${node.getAttribute("aria-label") ?? ""} ${node.textContent}`.includes(
            name,
          ),
      );
      if (found) return found;
      await wait(50);
    }
    throw new Stopped();
  };
  const point = async (node: HTMLElement) => {
    reveal(node, { block: "nearest" });
    const { left, top, width, height } = node.getBoundingClientRect();
    hand.hidden = false;
    hand.style.transform = `translate(${left + Math.min(width / 2, 90)}px, ${top + height / 2}px)`;
    await wait(850);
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
  return { wait, find, press, type, show };
}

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
const panes = (slides: boolean, notes: boolean, agent: boolean) => {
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
const reader = (page: number, deck = "moon") =>
  `/c/${COURSE}/d/${deck}/${page}`;

export type Scene = {
  /** Sets the stage and says which page to open. */
  open: () => string;
  /** Goes on from there, quickly and without a pointer. */
  prepare?: (find: Actor["find"]) => Promise<void>;
  tour?: (act: Actor, say: (step: string) => void) => Promise<void>;
};

export const scenes: Record<string, Scene> = {
  read: {
    open: () => {
      panes(true, true, false);
      return reader(3);
    },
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
    tour: async ({ wait, press, type, find }, say) => {
      say("tutor-ask");
      await wait(900);
      await type("textarea", asks.quarter.question);
      await press("button", "送出");
      await find("p", "完成，");
      say("tutor-cite");
      await wait(1800);
      await press("[role=log] button.timestamp", "03:16");
      await wait(4500);
    },
  },
  exam: {
    open: () => `/c/${COURSE}/exam/${EXAM}/quiz`,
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
  },
  handout: { open: () => `/c/${COURSE}/exam/${EXAM}/handout` },
  meeting: {
    open: () => "/record",
    prepare: async (find) => {
      (await find("button", "畫面與聲音")).click();
      (await find("button", "分享畫面並測試音訊")).click();
    },
  },
  speakers: {
    open: () => recorded(true),
    prepare: async (find) => {
      const filter = (await find("select")) as HTMLSelectElement;
      filter.value = "s3";
      filter.dispatchEvent(new Event("change", { bubbles: true }));
    },
  },
  voiceprint: {
    open: () => recorded(false),
    prepare: async (find) => {
      (await find("button", "編輯說話者 1")).click();
    },
  },
  library: {
    open: () => {
      recorded(true);
      return "/voiceprints";
    },
  },
  slides: {
    open: () => {
      panes(true, true, false);
      return reader(1, "telescope");
    },
  },
  export: {
    open: () => `/c/${COURSE}`,
    prepare: async (find) => {
      (await find("button", "課程的更多動作")).click();
      (await find("[role=menuitem]", "匯出網站")).click();
    },
  },
};

/** Something to press next to the demo that the app itself has no button for. */
export const helpers: Record<
  string,
  () => Promise<string | undefined> | string | undefined
> = {
  ...Object.fromEntries(
    [3, 4, 5].map((page) => [
      `page-${page}`,
      () => {
        panes(true, true, false);
        return reader(page);
      },
    ]),
  ),
  sample: () => {
    const field = document.querySelector("textarea");
    if (field && !field.disabled) fill(field, sampleAnswer);
    return undefined;
  },
};
