// Runs before the app. The demo lives in a frame on the landing page, so it must not write to the visitor's
// browser, take the keyboard focus, or scroll the page around it.

/** localStorage in the app's code (vite.config.mjs); gone when the page is. */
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
Object.assign(window, { demoStorage: store, EventSource: undefined });
export const storage = store as unknown as Storage;
export function clearStorage() {
  const theme = store.getItem("marginalia:theme");
  for (const key of Object.keys(store)) delete store[key];
  if (theme) store.setItem("marginalia:theme", theme);
}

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

/** Out of sight, everything on a timer waits. */
let away = false;
const { setInterval: every } = window;
window.setInterval = ((run: () => void, ms?: number) =>
  every(() => !away && run(), ms)) as typeof window.setInterval;
let playing: HTMLVideoElement[] = [];
export function setAway(next: boolean) {
  if (next === away) return;
  away = next;
  document.documentElement.toggleAttribute("data-away", away);
  if (away) {
    playing = [...document.querySelectorAll("video")].filter((v) => !v.paused);
    for (const video of playing) video.pause();
  } else
    for (const video of playing)
      if (video.isConnected) void video.play().catch(() => {});
}
export const isAway = () => away;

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
