// Run before the stylesheet so a saved choice applies on the first paint.
const themeKey = "marginalia-site-theme";
try {
  const choice = localStorage.getItem(themeKey);
  if (choice === "light" || choice === "dark")
    document.documentElement.dataset.theme = choice;
} catch {}
