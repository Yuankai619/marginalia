const root = document.documentElement;
const theme = document.querySelector(".theme");
const preference = window.matchMedia("(prefers-color-scheme: dark)");

function setTheme(dark) {
  root.dataset.theme = dark ? "dark" : "light";
  theme.setAttribute("aria-pressed", String(dark));
  tellDemo?.({ dark });
}
let tellDemo;

let saved = root.dataset.theme;
setTheme(saved ? saved === "dark" : preference.matches);
preference.addEventListener("change", () => {
  if (!saved) setTheme(preference.matches);
});
theme.hidden = false;
theme.addEventListener("click", () => {
  setTheme(root.dataset.theme !== "dark");
  saved = root.dataset.theme;
  try {
    localStorage.setItem(themeKey, saved);
  } catch {}
});

// --- The demo: the app itself in a frame (demo/main.tsx). This page has its tabs, captions and controls. ---

const text = JSON.parse(document.querySelector("#demo-text").textContent);
const stage = document.querySelector("#stage");
const screen = stage.querySelector(".screen");
const poster = screen.querySelector(".poster");
const failed = screen.querySelector(".failed");
const caption = stage.querySelector(".caption");
const play = stage.querySelector(".play");
const controls = stage.querySelectorAll(".guide button");
const tabs = [...document.querySelectorAll("[data-tab]")];
const tours = tabs.map((tab) => tab.dataset.tab);
const still = window.matchMedia("(prefers-reduced-motion: reduce)");

let tab = tours[0];
let scene = tab;
/** "off": the visitor has it. "on" and "paused": it is showing itself. */
let tour = "off";
let shown = new Set();
/** The first tour starts by itself, but only once its first step can be seen. */
let waits = true;
let frame;
/** The scene is up and can be used. Until then the controls around it do nothing. */
let ready = false;
let visible = false;
let engaged = false;

const send = (message) =>
  frame?.contentWindow?.postMessage(message, location.origin);
tellDemo = send;
/** Paused, out of sight or in a background tab, everything in the demo stands still. */
const hold = () => ready && send({ held: !visible || tour === "paused" });

function say(words, aloud) {
  // Read out what the visitor asked for, not every step the demo takes by itself.
  caption.setAttribute("aria-live", aloud ? "polite" : "off");
  caption.textContent = words;
}
function progress(done) {
  for (const node of tabs) node.style.setProperty("--done", done);
}
function setReady(next) {
  ready = next;
  screen.setAttribute("aria-busy", String(!next));
  // Not `disabled`: that would drop the keyboard focus of whoever just pressed one.
  for (const node of controls)
    node.setAttribute("aria-disabled", String(!next));
}
/** Runs `action` when a control is pressed that can be used. */
const press = (node, action) =>
  node.addEventListener("click", () => ready && action());

function setTour(next) {
  tour = next;
  const label = { on: text.pause, paused: text.resume, off: text.play }[tour];
  play.toggleAttribute("data-playing", tour === "on");
  play.setAttribute("aria-label", label);
  play.title = label;
  if (tour === "off") progress(1);
  hold();
  cover();
}

function select(id) {
  tab = id;
  for (const node of tabs) {
    const here = node.dataset.tab === id;
    node.setAttribute("aria-selected", String(here));
    node.tabIndex = here ? 0 : -1;
  }
  stage.setAttribute("aria-labelledby", `tab-${id}`);
  for (const node of stage.querySelectorAll(".chips"))
    node.hidden = node.dataset.for !== id;
}

/** Until someone presses it, scrolling over the demo scrolls this page. The first press is passed on. */
function cover() {
  const old = screen.querySelector(".cover");
  if (tour === "off" && engaged) return old?.remove();
  if (old || !ready) return;
  const node = document.createElement("div");
  node.className = "cover";
  node.addEventListener("click", (event) => {
    if (!ready) return;
    const { left, top } = frame.getBoundingClientRect();
    takeOver();
    send({ tap: { x: event.clientX - left, y: event.clientY - top } });
    frame.focus({ preventScroll: true });
  });
  screen.append(node);
}
function takeOver() {
  engaged = true;
  if (tour !== "off") say(text.try[tab], true);
  setTour("off");
}

/** Where the use cases without a button by the demo belong. */
const homes = {
  handout: "exam",
  voiceprint: "record",
  library: "record",
  export: "read",
};
function open(id, touring) {
  scene = id;
  const owner = tours.includes(id)
    ? id
    : document.querySelector(`.chips [data-scene="${id}"]`)?.closest(".chips")
        .dataset.for;
  select(owner ?? homes[id] ?? tab);
  engaged = !touring;
  if (touring) progress(0);
  load();
  setTour(touring ? "on" : "off");
  if (!touring) say(text.scenes[id] ?? text.try[id], true);
}

/** A new frame for every scene, so nothing of the one before goes on. That one stays up until the new one is ready. */
let old;
let timer;
function load() {
  if (ready) {
    old = frame;
    old.inert = true;
    old.removeAttribute("data-ready");
    old.setAttribute("data-old", "");
    send({ held: true });
  } else frame?.remove();
  setReady(false);
  failed.hidden = true;
  frame = document.createElement("iframe");
  frame.title = text.frame;
  // It never asks for these, and could not get them.
  frame.allow = "microphone 'none'; camera 'none'; display-capture 'none'";
  const dark = root.dataset.theme === "dark" ? "dark" : "light";
  frame.src = `/marginalia/demo/?scene=${scene}&theme=${dark}`;
  const mine = frame;
  // Its script tells this page that it runs before the frame has loaded.
  frame.addEventListener("load", () =>
    setTimeout(() => frame === mine && !mine.started && fail(), 500),
  );
  screen.append(frame);
  clearTimeout(timer);
  timer = setTimeout(fail, 20_000);
}
function fail() {
  if (failed.hidden === false) return;
  clearTimeout(timer);
  setReady(false);
  frame?.remove();
  old?.remove();
  frame = old = undefined;
  screen.querySelector(".cover")?.remove();
  poster.hidden = false;
  failed.hidden = false;
}
failed
  .querySelector("button")
  .addEventListener("click", () => open(scene, tour !== "off"));

window.addEventListener("message", ({ origin, source, data }) => {
  if (origin !== location.origin || source !== frame?.contentWindow) return;
  if (data.demo === "started") frame.started = true;
  else if (data.demo === "failed") fail();
  else if (data.demo === "open") {
    clearTimeout(timer);
    frame.toggleAttribute("data-ready", true);
    poster.hidden = true;
    old?.remove();
    old = undefined;
    setReady(true);
    send({ dark: root.dataset.theme === "dark" });
    hold();
    cover();
    if (tour !== "off") send({ tour: true, wait: waits });
  } else if (data.demo === "offer") {
    for (const node of stage.querySelectorAll("[data-help]"))
      node.hidden = !data.now.includes(node.dataset.help);
  } else if (data.demo === "step" && tour !== "off") {
    waits = false;
    const steps = Object.keys(text.steps).filter((id) => id.startsWith(tab));
    say(text.steps[data.step], false);
    progress((steps.indexOf(data.step) + 1) / (steps.length + 1));
  } else if (data.demo === "taken") takeOver();
  else if (data.demo === "end" && tour !== "off") {
    shown.add(tab);
    // Once round, then it waits to be used.
    const from = tours.indexOf(tab) + 1;
    const next = [...tours.slice(from), ...tours].find((id) => !shown.has(id));
    if (next) open(next, true);
    else {
      shown = new Set();
      open(tours[0], false);
      engaged = false;
    }
  }
});

press(play, () => {
  waits = false;
  if (tour === "off") {
    shown = new Set();
    return open(tab, true);
  }
  setTour(tour === "on" ? "paused" : "on");
});
press(stage.querySelector(".reset"), () => open(tab, false));

for (const node of tabs)
  node.addEventListener("click", () => open(node.dataset.tab, false));
document.querySelector(".tabs").addEventListener("keydown", (event) => {
  const now = tabs.indexOf(document.activeElement);
  const to = {
    ArrowRight: (now + 1) % tabs.length,
    ArrowLeft: (now + tabs.length - 1) % tabs.length,
    Home: 0,
    End: tabs.length - 1,
  }[event.key];
  if (to === undefined || now < 0) return;
  event.preventDefault();
  tabs[to].focus();
  tabs[to].click();
});

for (const button of stage.querySelectorAll("[data-scene]"))
  press(button, () => open(button.dataset.scene, false));
for (const button of document.querySelectorAll(".open"))
  button.addEventListener("click", () => {
    open(button.dataset.scene, false);
    stage.focus({ preventScroll: true });
    document
      .querySelector("#demo")
      .scrollIntoView({ behavior: still.matches ? "instant" : "smooth" });
  });
for (const kind of ["ask", "help"])
  for (const button of stage.querySelectorAll(`[data-${kind}]`))
    press(button, () => {
      takeOver();
      send({ [kind]: button.dataset[kind] });
    });

let near = false;
function look() {
  const next = near && !document.hidden;
  if (next === visible) return;
  visible = next;
  hold();
  if (!visible && ready) {
    engaged = false;
    cover();
  }
}
new IntersectionObserver(([entry]) => {
  near = entry.isIntersecting;
  look();
}).observe(screen);
document.addEventListener("visibilitychange", look);

setReady(false);
// The words and the picture come first; the demo starts loading once they are up.
if (!still.matches) setTour("on");
function begin() {
  const idle = window.requestIdleCallback ?? ((run) => setTimeout(run, 200));
  // Someone may have picked a scene already.
  idle(() => frame || load());
}
if (document.readyState === "complete") begin();
else window.addEventListener("load", begin, { once: true });

const copy = document.querySelector(".copy");
const command = document.querySelector("pre code");
const label = copy.textContent;
let reset;
copy.hidden = false;
copy.addEventListener("click", async () => {
  try {
    await navigator.clipboard.writeText(command.textContent);
    copy.textContent = copy.dataset.copied;
  } catch {
    window.getSelection().selectAllChildren(command);
    copy.textContent = copy.dataset.selected;
  }
  clearTimeout(reset);
  reset = setTimeout(() => {
    copy.textContent = label;
  }, 2000);
});
