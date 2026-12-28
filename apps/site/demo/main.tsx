import "./differences";
import { lazy, StrictMode, Suspense } from "react";
import { createRoot } from "react-dom/client";
import { LoadingState } from "@/components/ui/states";
import { TooltipProvider } from "@/components/ui/tooltip";
import { applyTheme } from "@/lib/theme";
import { asks } from "./course";
import { address, jump, Params, useAddress } from "./router";
import { hold, storage } from "./setup";
import { Toaster } from "./toast";
import {
  actor,
  fill,
  helpers,
  panes,
  reader,
  Stopped,
  scenes,
  visible,
} from "./tour";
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
  [/^\/record$/, Recordings, "record"],
  [/^\/record\/(?<id>[^/]+)$/, Results, "result"],
  [/^\/voiceprints$/, Library, "voiceprints"],
  [/^\/c\/(?<courseId>[^/]+)$/, CourseHome, "course"],
  [
    /^\/c\/(?<courseId>[^/]+)\/d\/(?<deckId>[^/]+)\/(?<slide>\d+)$/,
    Reader,
    "reader",
  ],
  [
    /^\/c\/(?<courseId>[^/]+)\/exam\/(?<examId>[^/]+)(\/(?<tab>\w+))?$/,
    Exam,
    "exam",
  ],
] as const;

function App() {
  const [path] = useAddress().split(/[?#]/);
  const found = routes.find(([pattern]) => pattern.test(path));
  const [pattern, Page, name] = found ?? [/^/, Courses, "courses"];
  return (
    <Params value={{ ...pattern.exec(path)?.groups }}>
      <Suspense fallback={<LoadingState className="h-dvh" />}>
        {/* For demo.css, which hides a few buttons by page. */}
        <div className="contents" data-page={name}>
          <Page />
        </div>
      </Suspense>
    </Params>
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

// A part of the app that does not arrive leaves a hole nobody can use; the landing page then offers to try again.
addEventListener("vite:preloadError", () => tell("failed"));

let signal = { stopped: true };
function halt() {
  signal.stopped = true;
  hand.hidden = true;
}
/** Stops what the demo was doing by itself and starts the next thing. */
function begin() {
  halt();
  signal = { stopped: false };
  return actor(signal, hand);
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

const query = new URLSearchParams(location.search);
const id = query.get("scene") ?? "";
const scene = scenes[id] ?? scenes.read;

/** Everything starts from a fresh page: the landing page loads this one again for another scene or to start over. */
async function open() {
  const { find } = begin();
  await scene.prepare?.(find);
  await find(...scene.ready);
  halt();
  tell("open");
  offer();
}

async function tour(wait: boolean) {
  const act = begin();
  const mine = signal;
  try {
    // The page has just opened, and the first thing to point at may be below the edge of the screen.
    if (wait) await act.seen(...scene.ready);
    await scene.tour?.(act, (step) => tell("step", { step }));
    tell("end");
  } catch (error) {
    if (!(error instanceof Stopped)) tell("taken");
  } finally {
    if (mine === signal) halt();
  }
}

/** Which shortcuts on the landing page have something to do right now. */
let offered = "";
function offer() {
  const now = Object.keys(helpers).filter((name) => helpers[name].when());
  if (String(now) === offered) return;
  offered = String(now);
  tell("offer", { now });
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

/** Goes to the slide the question is about and to the conversation, wherever the visitor has gone meanwhile. */
async function ask(name: string) {
  const { question, page } = asks[name];
  const { find } = begin();
  const field = "textarea[aria-label='輸入問題']";
  try {
    if (!address().includes("/d/moon/")) panes(true, false, true);
    if (address() !== reader(page)) jump(reader(page));
    const toggle = await find("[role=tab], header button", "AI 助教");
    if (!visible(field)) toggle.click();
    // An answer still being written comes first.
    await find("button", "送出");
    fill((await find(field)) as HTMLTextAreaElement, question);
    (await find("button:enabled", "送出")).click();
  } catch (error) {
    if (!(error instanceof Stopped)) throw error;
  }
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
  if (data.tour) void tour(data.wait);
  if (data.ask) void ask(data.ask);
  if (data.help) {
    halt();
    const to = helpers[data.help].run();
    if (to) jump(to);
  }
  if (data.tap) {
    halt();
    tap(data.tap.x, data.tap.y);
  }
  if (typeof data.held === "boolean") hold(data.held);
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

const dark = query.get("theme") === "dark";
storage.setItem("marginalia:theme", dark ? "dark" : "light");
applyTheme(dark ? "dark" : "light");
jump(scene.open());
createRoot(root).render(
  <StrictMode>
    <TooltipProvider delay={300}>
      <App />
    </TooltipProvider>
    <Toaster />
  </StrictMode>,
);
new MutationObserver(() => offered && offer()).observe(root, {
  childList: true,
  subtree: true,
  attributeFilter: ["disabled"],
});
tell("started");
open().catch(() => tell("failed"));
