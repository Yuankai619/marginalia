// Replaces apps/web/src/lib/assets.ts. A note edited here can name any image, and the browser would ask the site for
// it by that name; only the slides that come with the demo are ever fetched.
import * as app from "@/lib/assets";
import { COURSE, DECKS } from "./course";

export * from "@/lib/assets";

export const slideImage = (deck: string, index: number) =>
  app.siteUrl(
    `files/${COURSE}/generated/decks/${deck}/slides/${String(index).padStart(3, "0")}.webp`,
  );
const known = new Set(
  DECKS.flatMap(({ id, pages }) => pages.map((_, i) => slideImage(id, i + 1))),
);

export function imageUrl(...args: Parameters<typeof app.imageUrl>) {
  const url = app.imageUrl(...args);
  return url && known.has(url) ? url : null;
}
