// Unsaved text. Every editor (page notes, handout sections) goes through this file, and these are all the rules:
//
// Whose it is. A draft belongs to one thing, named by ids that are never used again (a course or exam that takes over
// a deleted one's name is another thing), and to the tab it was typed in. Tabs never write to each other's drafts.
// What is kept. Every change on screen goes through `put`, which stores it at the same time, so the two never differ.
// An image that is still uploading is stored as the text it replaced: after a reload the upload is gone. That text is
// remembered (`originals`) until editing ends and never holds another placeholder itself.
// Moving to another tab. Only when the tab that typed it is certainly gone: each tab holds a browser lock for as long
// as its page exists, however busy it is. Holding that lock, the draft is read again, stored here, and only then
// removed there. Where the browser has no such locks (plain http from another device) nobody can tell, so the text is
// offered as a copy, and the original goes once that copy is saved. A tab that is open after all and still shows the
// original stores it again right away (`keepAgain`).
// Replacing. Saving names the version the text was written on; when something else is saved by then, both are shown and
// the user picks. Text that was given up can be brought back only while nothing newer has been typed in its place.
// When its place is gone (a handout that got shorter) the text moves to a new one (`move`).
import { UPLOAD_PLACEHOLDER } from "./assets";

type Parts = (string | number)[];
export type Draft = {
  markdown: string;
  base: string;
  /** Of the saved text this was written on; null: there was nothing yet. */
  version: string | null;
  at?: number;
  /** Written while the tab held its lock, so the lock being free means the tab is gone. */
  held?: boolean;
  /** The draft of another tab that this is a copy of. */
  from?: { key: string; at?: number };
};

// Storage
const read = (key: string): Draft | null => {
  try {
    const draft = JSON.parse(localStorage.getItem(key) ?? "null");
    return typeof draft?.markdown === "string" && draft.markdown !== draft.base
      ? { ...draft, version: draft.version ?? null }
      : null;
  } catch {
    return null;
  }
};
/** False when the browser would not store it (full, or storage is blocked). */
const write = (key: string, draft: Draft | null) => {
  try {
    if (draft) localStorage.setItem(key, JSON.stringify(draft));
    else localStorage.removeItem(key);
    return true;
  } catch {
    return false;
  }
};

// Tabs. A tab finds its drafts again after a reload through sessionStorage, which the browser also copies into a
// duplicated tab: the id is taken out while the page is open and put back when it goes away, so only one has it.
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
const locks = typeof navigator === "undefined" ? undefined : navigator.locks;
const lockOf = (owner: string) => `marginalia:tab:${owner}`;
let held = false;
function hold() {
  held = false;
  // Never settles: the browser lets go of the lock when the page is gone, and not before.
  locks
    ?.request(lockOf(tab), () => {
      held = true;
      return new Promise<void>(() => {});
    })
    .catch(() => {});
}
hold();
if (typeof window !== "undefined") {
  window.addEventListener("pagehide", () => {
    try {
      sessionStorage.setItem(TAB, tab);
    } catch {}
  });
  // Back from the page cache: this document is live again, and may have lost its lock meanwhile.
  window.addEventListener("pageshow", (event) => {
    if (!event.persisted) return;
    takeTab();
    hold();
  });
}

const keyOf = (parts: Parts, owner = tab) =>
  `marginalia:draft:${parts.map(encodeURIComponent).join("/")}@${owner}`;
/** This tab's own draft. */
export const keptDraft = (parts: Parts) => read(keyOf(parts));
export const keepDraft = (parts: Parts, draft: Draft | null) =>
  write(keyOf(parts), draft && { ...draft, at: Date.now(), held });

/** The last part of every draft stored under `parts`, by any tab. */
export function draftsUnder(parts: Parts) {
  const prefix = `${keyOf(parts, "").slice(0, -1)}/`;
  try {
    return Object.keys(localStorage)
      .filter((key) => key.startsWith(prefix) && read(key))
      .map((key) => decodeURIComponent(key.slice(prefix.length).split("@")[0]));
  } catch {
    return [];
  }
}

type Found = { draft: Draft /** Its tab may still be open. */; copy: boolean };
/** The newest draft another tab left behind. `wanted` is asked again at the very moment of taking it over: a page that
 * is no longer shown must not take anything. */
export async function strayDraft(
  parts: Parts,
  wanted: () => boolean = () => true,
): Promise<Found | null> {
  const prefix = keyOf(parts, "");
  const own = keyOf(parts);
  const strays: [key: string, draft: Draft][] = [];
  try {
    for (const key of Object.keys(localStorage)) {
      const draft = key.startsWith(prefix) && key !== own ? read(key) : null;
      if (draft) strays.push([key, draft]);
    }
  } catch {}
  strays.sort(([, a], [, b]) => (b.at ?? 0) - (a.at ?? 0));
  let unsure: Found | null = null;
  for (const [key, draft] of strays) {
    if (!locks || !draft.held) {
      unsure ??= {
        draft: { ...draft, from: { key, at: draft.at } },
        copy: true,
      };
      continue;
    }
    const taken = await locks
      .request(
        lockOf(key.slice(prefix.length)),
        { ifAvailable: true },
        (lock) => {
          const now = lock && wanted() && !read(own) ? read(key) : null;
          // Without room for a second copy the original stays where it is.
          if (now && write(own, { ...now, held })) write(key, null);
          return now;
        },
      )
      .catch(() => null);
    if (taken) return { draft: taken, copy: false };
    if (!wanted()) return null;
  }
  return unsure;
}

/** For each upload placeholder, the text it was put in place of. */
export type Originals = Map<string, string>;
/** `markdown` with every upload placeholder replaced by what was there before. */
export function withoutUploads(
  markdown: string,
  originals: ReadonlyMap<string, string>,
) {
  let text = markdown;
  // A function: in a replacement string, `$$` (a formula) would mean something else.
  for (const [marker, original] of originals)
    text = text.replaceAll(marker, () => original);
  return text;
}
/** Before `marker` takes the place of `selected`, which may hold placeholders of uploads still running. */
export const rememberOriginal = (
  originals: Originals,
  marker: string,
  selected: string,
) => originals.set(marker, withoutUploads(selected, originals));

/** Both texts one after the other, for when the user wants to combine them by hand. */
export const bothVersions = (mine: string, theirs: string, heading: string) =>
  `${mine.trimEnd()}\n\n---\n\n## ${heading}\n\n${theirs}`;

/** Text as it is saved now. */
export type Text = { markdown: string; version: string | null };
/** What an editor edits. */
export type Target<S extends Text> = {
  parts: Parts;
  /** Saves on top of `version`, or says what is saved now (null: nothing) when that is another version. */
  write: (
    markdown: string,
    version: string | null,
    requireOpen: () => void,
  ) => Promise<{ saved: S } | { conflict: S | null }>;
  /** Shows what is saved now. */
  show: (saved: S | null) => void;
};
type Open<S extends Text> = Text & {
  target: Target<S>;
  base: string;
  from?: Draft["from"];
};
export type DraftState<S extends Text> = {
  open: Open<S> | null;
  dirty: boolean;
  saving: boolean;
  uploading: number;
  /** The browser would not store the text, and a reload would lose it. */
  unkept: boolean;
  /** What someone else saved meanwhile (null: it was deleted); undefined: nothing to decide. */
  conflict: S | null | undefined;
};
/** A draft moved or was replaced while saving. The old request no longer applies to the editor. */
export class Moved extends Error {}
/** Text the user gave up, for a while. */
export type GivenUp = { parts: Parts; draft: Draft };
const same = (a: Parts, b: Parts) => keyOf(a) === keyOf(b);

/** One editor on one page. It holds at most one open text; what the page shows comes from `state`. */
export class DraftSession<S extends Text> {
  state: DraftState<S> = {
    open: null,
    dirty: false,
    saving: false,
    uploading: 0,
    unkept: false,
    conflict: undefined,
  };
  /** Filled in by the editor. Kept after the upload ended, because undo can bring a placeholder back. */
  readonly originals: Originals = new Map();
  /** Take back what is on offer: text just given up, and a copy of another tab's draft. Both are called as soon as
   * something newer is typed; the copy belongs to the page shown, so it also goes when that is left. */
  readonly withdraw: { givenUp?: () => void; copy?: () => void } = {};
  private listeners = new Set<() => void>();
  private uploads = new Set<Promise<unknown>>();

  subscribe = (listener: () => void) => {
    this.listeners.add(listener);
    return () => {
      this.listeners.delete(listener);
    };
  };
  snapshot = () => this.state;
  private set(next: Partial<DraftState<S>>) {
    this.state = { ...this.state, ...next };
    for (const listener of this.listeners) listener();
  }
  /** The only way text gets on the screen or into storage. */
  private put(open: Open<S>) {
    const { target, base, version, from } = open;
    const markdown = withoutUploads(open.markdown, this.originals);
    const kept = keepDraft(
      target.parts,
      markdown === base ? null : { markdown, base, version, from },
    );
    this.set({ open, dirty: open.markdown !== base, unkept: !kept });
  }
  private isOpen(parts: Parts) {
    return !!this.state.open && same(this.state.open.target.parts, parts);
  }
  private takeBack(...offers: ("givenUp" | "copy")[]) {
    for (const offer of offers) {
      this.withdraw[offer]?.();
      delete this.withdraw[offer];
    }
  }

  /** Starts editing. Text still open for something else is given up; the page asks before that. Text this tab still has
   * for it from before comes back rather than being replaced by a fresh start. */
  start(target: Target<S>, saved: Text, markdown = saved.markdown) {
    this.discard();
    const kept = keptDraft(target.parts);
    if (kept) return this.accept(target, saved, kept);
    this.put({ target, markdown, base: markdown, version: saved.version });
    return null;
  }
  /** Nothing open: the editor also reports once more while it closes, and that must not open the text again. */
  change = (markdown: string) => {
    const { open } = this.state;
    if (!open || open.markdown === markdown) return;
    this.takeBack("givenUp", "copy");
    this.put({ ...open, markdown });
  };
  /** Another tab saved a copy of this text and removed what it took for a leftover. */
  keepAgain = () => {
    const { open, dirty } = this.state;
    if (open && dirty && !keptDraft(open.target.parts)) this.put(open);
  };
  /** Goes on with the open text as something new, because what it was written on no longer exists. False: nothing
   * was typed, or the new place has unsaved text of its own. */
  move(target: Target<S>) {
    const { open, dirty } = this.state;
    if (!open || !dirty) return false;
    const stays = same(open.target.parts, target.parts);
    if (!stays && keptDraft(target.parts)) return false;
    this.put({ ...open, target, base: "", version: null });
    this.set({ conflict: undefined });
    if (!stays && !this.state.unkept) keepDraft(open.target.parts, null);
    return true;
  }
  track<T>(upload: Promise<T>) {
    this.uploads.add(upload);
    this.set({ uploading: this.uploads.size });
    const settle = () => {
      this.uploads.delete(upload);
      this.set({ uploading: this.uploads.size });
    };
    upload.then(settle, settle);
    return upload;
  }

  /** `image`: an upload never finished. Failures other than a conflict are thrown; the text stays open and stored. */
  async save(): Promise<"saved" | "same" | "image" | "conflict" | "closed"> {
    const { open: started, saving } = this.state;
    if (!started || saving) return "closed";
    const { target } = started;
    this.set({ saving: true });
    try {
      // A placeholder is not the picture; wait for the real thing, and save the text as it is then.
      while (this.uploads.size) await Promise.allSettled([...this.uploads]);
      const open = this.state.open;
      if (open?.target !== target) return "closed";
      const { markdown } = open;
      if (UPLOAD_PLACEHOLDER.test(markdown)) return "image";
      if (markdown === open.base) return "same";
      // Reopening even the same section starts another edit. Typing in this one keeps its target.
      const requireOpen = () => {
        if (this.state.open?.target !== target) throw new Moved();
      };
      const outcome = await target.write(markdown, open.version, requireOpen);
      if ("conflict" in outcome) {
        requireOpen();
        this.set({ conflict: outcome.conflict });
        return "conflict";
      }
      const { saved } = outcome;
      if (open.from && read(open.from.key)?.at === open.from.at)
        write(open.from.key, null);
      target.show(saved);
      const now = this.state.open;
      // Whatever was typed while the request was on its way is written on top of what was just saved.
      if (now?.target === target)
        this.put({
          target,
          markdown: now.markdown,
          base: markdown,
          version: saved.version,
        });
      else if (keptDraft(target.parts)?.markdown === markdown)
        keepDraft(target.parts, null);
      return "saved";
    } finally {
      this.set({ saving: false });
    }
  }

  /** Stops editing and forgets the text. */
  discard() {
    const { open } = this.state;
    if (!open) return;
    keepDraft(open.target.parts, null);
    this.leave();
  }
  /** Stops editing; stored text waits for the next visit. */
  leave() {
    this.takeBack("copy");
    this.originals.clear();
    this.set({ open: null, dirty: false, unkept: false, conflict: undefined });
  }

  /** Keeps editing; the question comes back with the next save. */
  postpone() {
    this.set({ conflict: undefined });
  }
  /** Goes on with one's own text, alone or followed by the other, on top of what is saved now. */
  keepMine(heading?: string) {
    const { open, conflict } = this.state;
    if (!open || conflict === undefined) return;
    const base = conflict?.markdown ?? "";
    open.target.show(conflict);
    this.set({ conflict: undefined });
    this.put({
      ...open,
      base,
      version: conflict?.version ?? null,
      markdown:
        heading === undefined
          ? open.markdown
          : bothVersions(open.markdown, base, heading),
    });
  }
  /** Goes on with what is saved. Returns the text given up, for `bringBack`. */
  takeTheirs(): GivenUp | null {
    const { open, conflict } = this.state;
    if (!open || conflict === undefined) return null;
    const { target } = open;
    const draft = {
      markdown: withoutUploads(open.markdown, this.originals),
      base: conflict?.markdown ?? "",
      version: conflict?.version ?? null,
    };
    this.discard();
    target.show(conflict);
    return { parts: target.parts, draft };
  }
  /** `open`: back in the editor. `kept`: stored, the page of that text opens it. `newer`: something was typed there
   * since, and that is not replaced. */
  bringBack({ parts, draft }: GivenUp): "open" | "kept" | "newer" {
    const { open, dirty } = this.state;
    if (open && this.isOpen(parts)) {
      if (dirty) return "newer";
      this.put({ ...open, markdown: draft.markdown, version: draft.version });
      return "open";
    }
    if (keptDraft(parts)) return "newer";
    keepDraft(parts, draft);
    return "kept";
  }

  /** Reopens text that was never saved. `changed`: the saved text is another one by now, so saving will ask. A draft
   * whose tab may still be open is only returned; `accept` continues with a copy of it. */
  async restore(
    target: Target<S>,
    saved: Text,
    wanted: () => boolean = () => true,
  ): Promise<"restored" | "changed" | Draft | null> {
    const free = () => wanted() && !this.state.open;
    const own = free() ? keptDraft(target.parts) : null;
    const found = own
      ? { draft: own, copy: false }
      : await strayDraft(target.parts, free);
    if (!found || !free()) return null;
    const { draft, copy } = found;
    if (draft.markdown === saved.markdown) {
      if (!copy) keepDraft(target.parts, null);
      return null;
    }
    return copy ? draft : this.accept(target, saved, draft);
  }
  accept(
    target: Target<S>,
    saved: Text,
    draft: Draft,
  ): "restored" | "changed" | null {
    if (this.state.dirty) return null;
    this.takeBack("copy");
    // Still the version it was written on: if the text changed since, saving asks which one to keep.
    const { markdown, version, from } = draft;
    this.put({ target, markdown, base: saved.markdown, version, from });
    return version === saved.version ? "restored" : "changed";
  }
}
