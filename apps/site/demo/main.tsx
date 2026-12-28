import "./differences";
import { lazy, StrictMode, Suspense, useSyncExternalStore } from "react";
import { createRoot } from "react-dom/client";
import { LoadingState } from "@/components/ui/states";
import { TooltipProvider } from "@/components/ui/tooltip";
import { applyTheme } from "@/lib/theme";
import { asks } from "./course";
import { resetData } from "./data";
import { resetRecordings } from "./recordings";
import { jump, Params, useAddress } from "./router";
import { clearStorage, setAway, storage } from "./setup";
import { Toaster, toast } from "./toast";
import { actor, fill, helpers, Stopped, scenes } from "./tour";
import "./demo.css";

const Reader = lazy(() =>
  import("@/pages/Reader").then((m) => ({ default: m.Reader })),
);
const Exam = lazy(() =>
  import("@/pages/Exam").then((m) => ({ default: m.Exam })),
);
const CourseHome = lazy(() =>
  import("@/pages/CourseHome").then((m) => ({ default: m.CourseHome })),
);
const Courses = lazy(() =>
  import("@/pages/Courses").then((m) => ({ default: m.Courses })),
);
const Recordings = lazy(() => import("@/recordings/Recordings"));
const Results = lazy(() => import("@/recordings/Results"));
const Library = lazy(() => import("@/recordings/Library"));

const routes = [
  [/^\/record$/, Recordings],
  [/^\/record\/(?<id>[^/]+)$/, Results],
  [/^\/voiceprints$/, Library],
  [/^\/c\/(?<courseId>[^/]+)$/, CourseHome],
  [/^\/c\/(?<courseId>[^/]+)\/d\/(?<deckId>[^/]+)\/(?<slide>\d+)$/, Reader],
  [/^\/c\/(?<courseId>[^/]+)\/exam\/(?<examId>[^/]+)(\/(?<tab>\w+))?$/, Exam],
] as const;

// A new number throws the app away and starts it again.
let run = 0;
const listeners = new Set<() => void>();
const restart = () => {
  run++;
  for (const notify of listeners) notify();
};
const useRun = () =>
  useSyncExternalStore(
    (notify) => {
      listeners.add(notify);
      return () => listeners.delete(notify);
    },
    () => run,
  );

function App() {
  const key = useRun();
  const [path] = useAddress().split(/[?#]/);
  for (const [pattern, Page] of routes) {
    const match = pattern.exec(path);
    if (match)
      return (
        <Params key={key} value={{ ...match.groups }}>
          <Suspense fallback={<LoadingState className="h-dvh" />}>
            <Page />
          </Suspense>
        </Params>
      );
  }
  return (
    <Suspense key={key} fallback={<LoadingState className="h-dvh" />}>
      <Courses />
    </Suspense>
  );
}

const root = document.getElementById("root") as HTMLElement;
const hand = document.createElement("div");
hand.id = "hand";
hand.hidden = true;
hand.setAttribute("aria-hidden", "true");
hand.innerHTML =
  '<svg viewBox="0 0 24 24"><path d="M5 2.5v16l4.2-4 2.7 6.2 3-1.3-2.7-6H18z"/></svg>';
document.body.append(hand);

const tell = (type: string, detail: object = {}) =>
  parent.postMessage({ demo: type, ...detail }, location.origin);

let signal = { stopped: true, paused: false };
function halt() {
  signal.stopped = true;
  hand.hidden = true;
}

/** Someone took over: the tour ends where it is. */
function taken(event: Event) {
  if (!event.isTrusted) return;
  if (!signal.stopped) halt();
  tell("taken");
}
for (const type of ["pointerdown", "keydown"])
  addEventListener(type, taken, { capture: true, passive: true });
let wheel = Number.NEGATIVE_INFINITY;
addEventListener(
  "wheel",
  () => {
    wheel = performance.now();
  },
  { capture: true, passive: true },
);
addEventListener(
  "scroll",
  (event) => performance.now() - wheel < 150 && taken(event),
  { capture: true, passive: true },
);

async function open(id: string, tour: boolean) {
  const scene = scenes[id];
  if (!scene) return;
  halt();
  signal = { stopped: false, paused: false };
  const mine = signal;
  toast.dismiss();
  resetData();
  resetRecordings();
  clearStorage();
  jump(scene.open());
  restart();
  const stage = actor(mine, hand, false);
  try {
    // The page before it is still there until the next frame or so.
    await stage.wait(100);
    await scene.prepare?.(stage.find);
    tell("open", { scene: id });
    if (!tour || !scene.tour) return;
    await scene.tour(actor(mine, hand), (step) => tell("step", { step }));
    if (!mine.stopped) tell("end", { scene: id });
  } catch (error) {
    if (!(error instanceof Stopped)) throw error;
  } finally {
    if (mine === signal) halt();
  }
}

/** The first press lands on the landing page's cover over the demo, which passes it on. */
function tap(x: number, y: number) {
  const node = document
    .elementFromPoint(x, y)
    ?.closest<HTMLElement>(
      "a, button, label, input, select, textarea, video, [role]",
    );
  if (node instanceof HTMLSelectElement)
    try {
      node.showPicker();
    } catch {}
  else if (node?.matches("input, textarea, video")) node.focus();
  if (!(node instanceof HTMLVideoElement)) node?.click();
}

async function ask(id: string) {
  const { question } = asks[id];
  const { find } = actor({ stopped: false, paused: false }, hand, false);
  const field = document.querySelector<HTMLTextAreaElement>(
    "textarea[aria-label='輸入問題']",
  );
  if (!field) await open("tutor", false);
  fill((field ?? (await find("textarea"))) as HTMLTextAreaElement, question);
  (await find("button", "送出")).click();
}

function setTheme(dark: boolean) {
  const button = document.querySelector<HTMLElement>(
    dark ? "[aria-label='切換成深色']" : "[aria-label='切換成淺色']",
  );
  if (button) return button.click();
  storage.setItem("marginalia:theme", dark ? "dark" : "light");
  applyTheme(dark ? "dark" : "light");
}

addEventListener("message", ({ origin, source, data }) => {
  if (origin !== location.origin || source !== parent) return;
  if (data.open) void open(data.open, data.tour);
  if (data.ask) {
    halt();
    void ask(data.ask);
  }
  if (data.help) {
    halt();
    const to = helpers[data.help]?.();
    if (typeof to === "string") {
      jump(to);
      restart();
    }
  }
  if (data.tap) {
    halt();
    tap(data.tap.x, data.tap.y);
  }
  if (typeof data.paused === "boolean") signal.paused = data.paused;
  if (typeof data.away === "boolean") setAway(data.away);
  if (typeof data.dark === "boolean") setTheme(data.dark);
});

// Marks the sentence the lecture is at, wherever the app is showing the transcript.
document.addEventListener(
  "timeupdate",
  ({ target }) => {
    if (!(target instanceof HTMLVideoElement)) return;
    const rows = [
      ...document.querySelectorAll<HTMLElement>("[data-select-source] > li"),
    ];
    const starts = rows.map((row) => {
      const [m, s] = (row.querySelector("button")?.textContent ?? "0:0").split(
        ":",
      );
      return Number(m) * 60 + Number(s);
    });
    const now = starts.findLastIndex(
      (start) => start <= target.currentTime + 0.3,
    );
    rows.forEach((row, i) => {
      const here = i === now && target.currentTime < starts[i] + 30;
      if (here && !row.hasAttribute("data-demo-now"))
        row.scrollIntoView({ block: "nearest" });
      row.toggleAttribute("data-demo-now", here);
    });
  },
  true,
);

const query = new URLSearchParams(location.search);
storage.setItem(
  "marginalia:theme",
  query.get("theme") === "dark" ? "dark" : "light",
);
applyTheme(query.get("theme") === "dark" ? "dark" : "light");
jump("/record");
createRoot(root).render(
  <StrictMode>
    <TooltipProvider delay={300}>
      <App />
    </TooltipProvider>
    <Toaster />
  </StrictMode>,
);
tell("ready");
