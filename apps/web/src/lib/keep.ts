// Small things worth keeping across a reload: where each deck was left. Unsaved text is in drafts.ts.

const read = <T>(key: string, fallback: T): T => {
  try {
    return (JSON.parse(localStorage.getItem(key) ?? "null") as T) ?? fallback;
  } catch {
    return fallback;
  }
};
const write = (key: string, value: unknown) => {
  try {
    localStorage.setItem(key, JSON.stringify(value));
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
