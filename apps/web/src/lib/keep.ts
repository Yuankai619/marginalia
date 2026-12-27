// Small things worth keeping across a reload: where each deck was left, and text that was typed but not saved.

const read = <T>(key: string, fallback: T): T => {
  try {
    return (JSON.parse(localStorage.getItem(key) ?? "null") as T) ?? fallback;
  } catch {
    return fallback;
  }
};
/** False when the browser would not store it (full, or storage is blocked). */
const write = (key: string, value: unknown) => {
  try {
    if (value === null) localStorage.removeItem(key);
    else localStorage.setItem(key, JSON.stringify(value));
    return true;
  } catch {
    return false;
  }
};

const PLACES = "marginalia:places";
/** The page each deck (or, as `exam:<id>`, the section each handout) of a course was last open on. */
export const places = (courseId: string) =>
  read<Record<string, Record<string, number>>>(PLACES, {})[courseId] ?? {};
export function rememberPlace(courseId: string, deckId: string, slide: number) {
  const all = read<Record<string, Record<string, number>>>(PLACES, {});
  write(PLACES, { ...all, [courseId]: { ...all[courseId], [deckId]: slide } });
}

// Every tab keeps its own drafts, so two tabs on one page never overwrite each other's text. A tab finds its drafts
// again after a reload through sessionStorage, which the browser also copies into a duplicated tab: the id is taken
// out while the page is open and put back when it goes away, so only one open tab ever has it.
const TAB = "marginalia:tab";
const newId = () => Math.random().toString(36).slice(2, 12);
function takeTab() {
  try {
    const id = sessionStorage.getItem(TAB);
    sessionStorage.removeItem(TAB);
    return id || newId();
  } catch {
    return newId();
  }
}
const tab = takeTab();
if (typeof window !== "undefined") {
  window.addEventListener("pagehide", () => {
    try {
      sessionStorage.setItem(TAB, tab);
    } catch {}
  });
  // Back from the page cache: this document is live again.
  window.addEventListener("pageshow", (event) => {
    if (event.persisted) takeTab();
  });
}

type TabMessage = { ask: string } | { here: string };
const tabs =
  typeof BroadcastChannel === "undefined"
    ? null
    : new BroadcastChannel("marginalia:tabs");
tabs?.addEventListener("message", ({ data }: MessageEvent<TabMessage>) => {
  if ("ask" in data && data.ask === tab) tabs.postMessage({ here: tab });
});
/** Which of these tabs are still open. Tabs that are gone never answer, so this waits a moment. */
function openTabs(ids: string[], wait = 150): Promise<Set<string>> {
  const open = new Set<string>();
  if (!tabs || !ids.length) return Promise.resolve(open);
  return new Promise((resolve) => {
    const listen = ({ data }: MessageEvent<TabMessage>) => {
      if ("here" in data) open.add(data.here);
    };
    tabs.addEventListener("message", listen);
    for (const ask of ids) tabs.postMessage({ ask });
    setTimeout(() => {
      tabs.removeEventListener("message", listen);
      resolve(open);
    }, wait);
  });
}

type Parts = (string | number)[];
/** Unsaved text, what it was written on top of, and that text's version (null: there was nothing yet). */
export type Draft = {
  markdown: string;
  base: string;
  version: string | null;
  at?: number;
};
const draftKey = (parts: Parts, owner = tab) =>
  `marginalia:draft:${parts.map(encodeURIComponent).join("/")}@${owner}`;
const readDraft = (key: string) => {
  const draft = read<Draft | null>(key, null);
  return typeof draft?.markdown === "string" && draft.markdown !== draft.base
    ? { ...draft, version: draft.version ?? null }
    : null;
};
/** False when the browser could not keep it, and a reload would lose the text. */
export const keepDraft = (parts: Parts, draft: Draft | null) =>
  write(draftKey(parts), draft && { ...draft, at: Date.now() });
/** This tab's own draft. */
export const keptDraft = (parts: Parts) => readDraft(draftKey(parts));
/** The newest draft left behind by a tab that is gone; from now on it belongs to this tab. */
export async function adoptDraft(parts: Parts): Promise<Draft | null> {
  const prefix = draftKey(parts, "");
  const found = new Map<string, Draft>();
  try {
    for (const key of Object.keys(localStorage)) {
      const draft =
        key.startsWith(prefix) && key !== draftKey(parts) && readDraft(key);
      if (draft) found.set(key, draft);
    }
  } catch {}
  if (!found.size) return null;
  const owner = (key: string) => key.slice(prefix.length);
  const open = await openTabs([...found.keys()].map(owner));
  const [left] = [...found]
    .filter(([key]) => !open.has(owner(key)) && localStorage.getItem(key))
    .sort(([, a], [, b]) => (b.at ?? 0) - (a.at ?? 0));
  if (!left) return keptDraft(parts); // another call for the same page may just have taken it
  const [key, draft] = left;
  if (write(draftKey(parts), draft)) write(key, null);
  return draft;
}
