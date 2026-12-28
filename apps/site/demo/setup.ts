// Runs before the app. The demo lives in a frame on the landing page, so it must not write to the visitor's
// browser, take the keyboard focus, or scroll the page around it.

/** localStorage and sessionStorage in the app's code (vite.config.mjs); gone when the page is. */
class Memory {
  [key: string]: unknown;
  getItem(key: string) {
    return Object.hasOwn(this, key) ? (this[key] as string) : null;
  }
  setItem(key: string, value: string) {
    this[key] = String(value);
  }
  removeItem(key: string) {
    delete this[key];
  }
}
const store = new Memory();
Object.assign(window, {
  demoStorage: store,
  demoSession: new Memory(),
  EventSource: undefined,
});
export const storage = store as unknown as Storage;

const { focus } = HTMLElement.prototype;
HTMLElement.prototype.focus = function (options) {
  if (document.hasFocus())
    focus.call(this, { ...options, preventScroll: true });
  // A focused field out of sight inside the demo still has to come into view.
  if (document.activeElement === this) reveal(this);
};

/** scrollIntoView for the panes in here only: the browser's own also scrolls the landing page. */
export function reveal(
  node: Element,
  { block = "nearest", inline = "nearest" }: ScrollIntoViewOptions = {},
) {
  for (let box = node.parentElement; box; box = box.parentElement) {
    const root = box === document.documentElement;
    const { overflowX, overflowY } = getComputedStyle(box);
    const inner = node.getBoundingClientRect();
    const outer = root
      ? new DOMRect(0, 0, innerWidth, innerHeight)
      : box.getBoundingClientRect();
    const shift = (
      place: ScrollLogicalPosition,
      start: number,
      end: number,
      from: number,
      to: number,
    ) => {
      if (place === "center") return (start + end - from - to) / 2;
      if (place === "start" || (start < from && place === "nearest"))
        return start - from;
      return end > to ? Math.min(end - to, start - from) : 0;
    };
    if (root || /auto|scroll/.test(overflowY))
      box.scrollTop += shift(
        block,
        inner.top,
        inner.bottom,
        outer.top,
        outer.bottom,
      );
    if (root || /auto|scroll/.test(overflowX))
      box.scrollLeft += shift(
        inline,
        inner.left,
        inner.right,
        outer.left,
        outer.right,
      );
  }
}
Element.prototype.scrollIntoView = function (options) {
  reveal(this, typeof options === "object" ? options : { block: "start" });
};

// Paused or out of sight, the demo stands still: its clock, its timers and its players. `hold` goes for all of them.
let since: number | null = null;
let lost = 0;
const clock = performance.now.bind(performance);
performance.now = () => (since ?? clock()) - lost;
const late = new Map<number, () => void>();
const { setInterval: every, setTimeout: after, clearTimeout: drop } = window;
window.setInterval = ((run: () => void, ms?: number) =>
  every(() => since === null && run(), ms)) as typeof window.setInterval;
window.setTimeout = ((run: (...args: unknown[]) => void, ms, ...args) => {
  const id = after(() => {
    if (since === null) run(...args);
    else late.set(id, () => run(...args));
  }, ms);
  return id;
}) as typeof window.setTimeout;
window.clearTimeout = (id) => {
  late.delete(Number(id));
  drop(id);
};
// The recordings are silent. Saying so lets them play before anyone has pressed anything.
const { play } = HTMLMediaElement.prototype;
HTMLMediaElement.prototype.play = function () {
  this.muted = true;
  return play.call(this);
};
const playing = new Set<HTMLMediaElement>();
const stop = (media: HTMLMediaElement) => {
  playing.add(media);
  media.pause();
};
document.addEventListener(
  "play",
  ({ target }) => since !== null && stop(target as HTMLMediaElement),
  true,
);
export function hold(on: boolean) {
  if (on === (since !== null)) return;
  document.documentElement.toggleAttribute("data-held", on);
  if (on) {
    since = clock();
    for (const media of document.querySelectorAll<HTMLMediaElement>(
      "video, audio",
    ))
      if (!media.paused) stop(media);
    return;
  }
  lost += clock() - (since ?? 0);
  since = null;
  for (const media of playing)
    if (media.isConnected) void media.play().catch(() => {});
  playing.clear();
  const waiting = [...late.values()];
  late.clear();
  for (const run of waiting) run();
}

// Captions reach the players as blob: files, which the site's CSP refuses. Same cues, added by hand.
const captions = new Map<string, Promise<string>>();
const objectUrl = URL.createObjectURL.bind(URL);
URL.createObjectURL = (source) => {
  if (!(source instanceof Blob) || source.type !== "text/vtt")
    return objectUrl(source);
  const url = `${import.meta.env.BASE_URL}captions.vtt?${captions.size}`;
  captions.set(url, source.text());
  return url;
};
const seconds = (stamp: string) =>
  stamp.split(":").reduce((sum, part) => sum * 60 + Number(part), 0);
document.addEventListener(
  "load",
  async ({ target }) => {
    if (!(target instanceof HTMLTrackElement)) return;
    const text = await captions.get(target.getAttribute("src") ?? "");
    for (const cue of (text ?? "").split("\n\n").slice(1)) {
      const [times, ...lines] = cue.trim().split("\n");
      const [start, end] = times.split(" --> ").map(seconds);
      if (end > start)
        target.track.addCue(new VTTCue(start, end, lines.join("\n")));
    }
  },
  true,
);
new MutationObserver(() => {
  for (const { track } of document.querySelectorAll("track"))
    if (track.mode === "disabled") track.mode = "showing";
}).observe(document, { childList: true, subtree: true });
