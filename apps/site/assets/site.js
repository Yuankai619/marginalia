const root = document.documentElement;
const theme = document.querySelector(".theme");
const preference = window.matchMedia("(prefers-color-scheme: dark)");

function setTheme(dark) {
  root.dataset.theme = dark ? "dark" : "light";
  theme.setAttribute("aria-pressed", String(dark));
  for (const source of document.querySelectorAll("source[data-dark]")) {
    source.media = dark ? source.dataset.dark : "not all";
  }
}

const key = "marginalia-site-theme";
let saved;
try {
  saved = localStorage.getItem(key);
} catch {}
setTheme(saved ? saved === "dark" : preference.matches);
preference.addEventListener("change", () => {
  if (!saved) setTheme(preference.matches);
});
theme.hidden = false;
theme.addEventListener("click", () => {
  setTheme(root.dataset.theme !== "dark");
  saved = root.dataset.theme;
  try {
    localStorage.setItem(key, saved);
  } catch {}
});

const dialog = document.querySelector("dialog");
for (const link of document.querySelectorAll(".zoom")) {
  link.addEventListener("click", (event) => {
    if (event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return;
    event.preventDefault();
    const original = link.querySelector("img");
    const image = new Image();
    image.src = original.currentSrc;
    image.alt = original.alt;
    dialog.append(image);
    dialog.showModal();
  });
}
dialog.addEventListener("click", (event) => {
  if (event.target === dialog) dialog.close();
});
dialog.addEventListener("close", () => dialog.querySelector("img")?.remove());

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
