const root = document.documentElement;
const theme = document.querySelector(".theme");
const preference = window.matchMedia("(prefers-color-scheme: dark)");

function setTheme(dark) {
  root.dataset.theme = dark ? "dark" : "light";
  theme.setAttribute("aria-pressed", String(dark));
}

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

const dialog = document.querySelector("dialog");
const pan = dialog.querySelector(".pan");
for (const link of document.querySelectorAll(".zoom")) {
  link.addEventListener("click", (event) => {
    if (event.metaKey || event.ctrlKey || event.shiftKey || event.altKey)
      return;
    event.preventDefault();
    const image = new Image();
    image.src = link.href;
    image.alt = link.querySelector("img").alt;
    pan.replaceChildren(image);
    dialog.showModal();
    pan.scrollTo(0, 0);
  });
}
dialog.addEventListener("click", (event) => {
  if (event.target === dialog) dialog.close();
});
dialog.addEventListener("close", () => pan.replaceChildren());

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
