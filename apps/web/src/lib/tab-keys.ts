import type { KeyboardEvent } from "react";

/**
 * Arrow keys inside a tablist, for keyboard users only: after a mouse click on a tab the arrows keep paging through
 * the slides, as they do everywhere else in the reader.
 */
export function tabKeys(event: KeyboardEvent<HTMLElement>) {
  const step = { ArrowLeft: -1, ArrowRight: 1 }[event.key];
  const tab = event.target as HTMLElement;
  if (!step || tab.role !== "tab" || !tab.matches(":focus-visible")) return;
  event.preventDefault();
  event.stopPropagation();
  const all = [
    ...event.currentTarget.querySelectorAll<HTMLElement>("[role='tab']"),
  ];
  const next = all[(all.indexOf(tab) + step + all.length) % all.length];
  next?.focus();
  next?.click();
}
