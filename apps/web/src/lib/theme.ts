import { useEffect, useState, useSyncExternalStore } from "react";

const KEY = "marginalia:theme";
type Theme = "light" | "dark";

const subscribe = (notify: () => void) => {
  const observer = new MutationObserver(notify);
  observer.observe(document.documentElement, {
    attributes: true,
    attributeFilter: ["class"],
  });
  return () => observer.disconnect();
};
const isDark = () => document.documentElement.classList.contains("dark");

/** Tracks the `dark` class on <html>, so non-React renderers (mermaid) can follow the theme. */
export const useDark = () =>
  useSyncExternalStore(subscribe, isDark, () => false);

/** The saved theme, else the system preference. main.tsx applies it before the first paint. */
export function initialTheme(): Theme {
  try {
    const value = localStorage.getItem(KEY);
    if (value === "light" || value === "dark") return value;
  } catch {}
  return window.matchMedia?.("(prefers-color-scheme: dark)").matches
    ? "dark"
    : "light";
}

export function applyTheme(theme: Theme) {
  document.documentElement.classList.toggle("dark", theme === "dark");
  document
    .querySelector('meta[name="theme-color"]')
    ?.setAttribute("content", theme === "dark" ? "#131311" : "#fcfcfa");
}

export function useTheme() {
  const [theme, setTheme] = useState<Theme>(initialTheme);
  useEffect(() => applyTheme(theme), [theme]);
  // Until someone picks a theme here, keep following the system, also when it changes during the day.
  useEffect(() => {
    const system = window.matchMedia("(prefers-color-scheme: dark)");
    const follow = () => setTheme(initialTheme());
    system.addEventListener("change", follow);
    return () => system.removeEventListener("change", follow);
  }, []);
  const toggle = () => {
    const next = theme === "dark" ? "light" : "dark";
    try {
      localStorage.setItem(KEY, next);
    } catch {}
    setTheme(next);
  };
  return [theme, toggle] as const;
}
