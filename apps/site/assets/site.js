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
const caption = stage.querySelector(".caption");
const play = stage.querySelector(".play");
const tabs = [...document.querySelectorAll("[data-tab]")];
const tours = tabs.map((tab) => tab.dataset.tab);
const still = window.matchMedia("(prefers-reduced-motion: reduce)");

tellDemo = (message) => send(message);

let tab = tours[0];
let scene = tab;
/** "off": the visitor has it. "on" and "paused": it is showing itself. */
let tour = "off";
let shown = new Set();
let frame;
let ready = false;
let visible = false;

const send = (message) =>
  frame?.contentWindow.postMessage(message, location.origin);

function say(words, aloud) {
  // Read out what the visitor asked for, not every step the demo takes by itself.
  caption.setAttribute("aria-live", aloud ? "polite" : "off");
  caption.textContent = words;
}
function progress(done) {
  for (const node of tabs) node.style.setProperty("--done", done);
}
function setTour(next) {
  tour = next;
  const label = { on: text.pause, paused: text.resume, off: text.play }[tour];
  play.toggleAttribute("data-playing", tour === "on");
  play.setAttribute("aria-label", label);
  play.title = label;
  if (tour === "off") progress(1);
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
    const { left, top } = frame.getBoundingClientRect();
    takeOver();
    send({ tap: { x: event.clientX - left, y: event.clientY - top } });
    frame.focus({ preventScroll: true });
  });
  screen.append(node);
}
let engaged = false;
function takeOver() {
  engaged = true;
  if (tour !== "off") say(text.try[tab], true);
  setTour("off");
}

function open(id, touring) {
  scene = id;
  const owner = tours.includes(id)
    ? id
    : document.querySelector(`.chips [data-scene="${id}"]`)?.closest(".chips")
        .dataset.for;
  select(owner ?? homes[id] ?? tab);
  engaged = !touring;
  if (touring) progress(0);
  setTour(touring ? "on" : "off");
  if (!touring) say(text.scenes[id] ?? text.try[id], true);
  if (ready) send({ open: id, tour: touring });
  else load();
}
/** Where the use cases without a button by the demo belong. */
const homes = { voiceprint: "record", library: "record", export: "read" };

function load() {
  if (frame) return;
  frame = document.createElement("iframe");
  frame.title = text.frame;
  // It never asks for these, and could not get them.
  frame.allow = "microphone 'none'; camera 'none'; display-capture 'none'";
  const dark = root.dataset.theme === "dark" ? "dark" : "light";
  frame.src = `/marginalia/demo/?theme=${dark}`;
  screen.append(frame);
}

window.addEventListener("message", ({ origin, source, data }) => {
  if (origin !== location.origin || source !== frame?.contentWindow) return;
  if (data.demo === "ready") {
    ready = true;
    send({ away: !visible });
    send({ open: scene, tour: tour !== "off" });
    if (tour === "paused") send({ paused: true });
    cover();
  } else if (data.demo === "open") {
    frame.toggleAttribute("data-ready", true);
    screen.querySelector(".poster").hidden = true;
  } else if (data.demo === "step" && tour !== "off") {
    const steps = Object.keys(text.steps).filter((id) => id.startsWith(tab));
    say(text.steps[data.step], false);
    progress((steps.indexOf(data.step) + 1) / (steps.length + 1));
  } else if (data.demo === "taken") takeOver();
  else if (data.demo === "end") {
    shown.add(data.scene);
    // Once round, then it waits to be used.
    const from = tours.indexOf(data.scene) + 1;
    const next = [...tours.slice(from), ...tours].find((id) => !shown.has(id));
    if (next) open(next, true);
    else {
      shown = new Set();
      open(tours[0], false);
      engaged = false;
      cover();
    }
  }
});

play.addEventListener("click", () => {
  if (tour === "off") {
    shown = new Set();
    return open(tab, true);
  }
  setTour(tour === "on" ? "paused" : "on");
  send({ paused: tour === "paused" });
});
stage.querySelector(".reset").addEventListener("click", () => open(tab, false));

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

for (const button of document.querySelectorAll("[data-scene]"))
  button.addEventListener("click", () => {
    open(button.dataset.scene, false);
    if (stage.contains(button)) return;
    stage.focus({ preventScroll: true });
    document
      .querySelector("#demo")
      .scrollIntoView({ behavior: still.matches ? "instant" : "smooth" });
  });
for (const kind of ["ask", "help"])
  for (const button of stage.querySelectorAll(`[data-${kind}]`))
    button.addEventListener("click", () => {
      takeOver();
      send({ [kind]: button.dataset[kind] });
    });

/** Out of sight or in a background tab, everything in the demo stands still. */
let near = false;
function look() {
  const next = near && !document.hidden;
  if (next === visible) return;
  visible = next;
  send({ away: !visible });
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

// The words and the picture come first; the demo starts loading once they are up.
if (!still.matches) setTour("on");
function begin() {
  const idle = window.requestIdleCallback ?? ((run) => setTimeout(run, 200));
  idle(load);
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
