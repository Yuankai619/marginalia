// Small things worth keeping across a reload: where each deck was left, and text that was typed but not saved.

const read = <T>(key: string, fallback: T): T => {
  try {
    return (JSON.parse(localStorage.getItem(key) ?? "null") as T) ?? fallback;
  } catch {
    return fallback;
  }
};
const write = (key: string, value: unknown) => {
  try {
    if (value === null) localStorage.removeItem(key);
    else localStorage.setItem(key, JSON.stringify(value));
  } catch {}
};

const PLACES = "marginalia:places";
/** The page each deck (or, as `exam:<id>`, the section each handout) of a course was last open on. */
export const places = (courseId: string) =>
  read<Record<string, Record<string, number>>>(PLACES, {})[courseId] ?? {};
export function rememberPlace(courseId: string, deckId: string, slide: number) {
  const all = read<Record<string, Record<string, number>>>(PLACES, {});
  write(PLACES, { ...all, [courseId]: { ...all[courseId], [deckId]: slide } });
}

/** Unsaved text; `base` is what it was written on top of, so a later change underneath can be noticed. */
export type Draft = { markdown: string; base: string };
const draftKey = (parts: (string | number)[]) =>
  `marginalia:draft:${parts.join("/")}`;
export const keepDraft = (parts: (string | number)[], draft: Draft | null) =>
  write(draftKey(parts), draft);
export function keptDraft(parts: (string | number)[]): Draft | null {
  const draft = read<Draft | null>(draftKey(parts), null);
  return typeof draft?.markdown === "string" && draft.markdown !== draft.base
    ? draft
    : null;
}
