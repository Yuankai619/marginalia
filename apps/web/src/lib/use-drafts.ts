import { useEffect, useRef, useState, useSyncExternalStore } from "react";
import { useBlocker } from "react-router-dom";
import { toast } from "sonner";
import { ConflictError } from "./adapter";
import { DraftSession, Moved, type Target, type Text } from "./drafts";
import type { Strings } from "./i18n";
import { errorMessage } from "./utils";

/** A save as the session wants it: being refused for another version is an answer, not a failure. */
export const answered = <S extends Text>(saving: Promise<S>) =>
  saving.then(
    (saved) => ({ saved }),
    (reason) => {
      if (reason instanceof ConflictError)
        return { conflict: reason.current as unknown as S | null };
      throw reason;
    },
  );

/** The editing side of a page: one draft session (the rules are in drafts.ts) and how it talks to the user.
 * `visit` opens the page of a text that was brought back after the user had moved on. */
export function useDrafts<S extends Text>(t: Strings, visit: () => void) {
  const [session] = useState(() => new DraftSession<S>());
  const state = useSyncExternalStore(session.subscribe, session.snapshot);
  const visitRef = useRef(visit);
  visitRef.current = visit;

  // Leaving inside the app and leaving the app are two different events.
  const unsaved = state.dirty || state.saving;
  const blocker = useBlocker(unsaved);
  useEffect(() => {
    if (!unsaved) return;
    const unload = (event: BeforeUnloadEvent) => event.preventDefault();
    window.addEventListener("beforeunload", unload);
    return () => window.removeEventListener("beforeunload", unload);
  }, [unsaved]);
  useEffect(() => () => session.leave(), [session]);
  useEffect(() => {
    // `pageshow`: changes made while this page was in the page cache are not reported.
    window.addEventListener("storage", session.keepAgain);
    window.addEventListener("pageshow", session.keepAgain);
    return () => {
      window.removeEventListener("storage", session.keepAgain);
      window.removeEventListener("pageshow", session.keepAgain);
    };
  }, [session]);

  const tell = (opened: "restored" | "changed" | null) => {
    if (opened)
      toast(t.restored, {
        description: opened === "changed" ? t.draftChanged : undefined,
      });
    return opened !== null;
  };
  /** Starts editing; says so when that brought back earlier text. */
  const start = (target: Target<S>, saved: Text, markdown?: string) =>
    tell(session.start(target, saved, markdown));
  /** Reopens unsaved text, or offers a copy of it; `opened` runs once the editor has it. False: there is none.
   * `quiet`: the page itself says that the text is back. */
  const reopen = async (
    target: Target<S>,
    saved: Text,
    wanted: () => boolean,
    opened?: () => void,
    quiet = false,
  ) => {
    const found = await session.restore(target, saved, wanted);
    if (!found) return false;
    if (typeof found === "string") {
      opened?.();
      return quiet || tell(found);
    }
    session.withdraw.copy?.();
    const offer = toast(t.elsewhere, {
      description: t.elsewhereHint,
      duration: Number.POSITIVE_INFINITY,
      closeButton: true,
      action: {
        label: t.continueHere,
        onClick: () => {
          if (session.accept(target, saved, found)) opened?.();
          else toast(t.newerDraft);
        },
      },
    });
    session.withdraw.copy = () => toast.dismiss(offer);
    return true;
  };
  /** True when everything typed so far is saved. */
  const save = async () => {
    try {
      const outcome = await session.save();
      if (outcome === "image")
        toast.error(t.imageMissing, { description: t.imageMissingHint });
      return (
        (outcome === "saved" || outcome === "same") && !session.state.dirty
      );
    } catch (error) {
      if (error instanceof Moved) return false;
      toast.error(t.saveFailed, { description: errorMessage(error) });
      return false;
    }
  };
  const resolve = (choice: "mine" | "theirs" | "both") => {
    if (choice === "mine") {
      session.keepMine();
      return void save();
    }
    if (choice === "both") return session.keepMine(t.conflict.otherVersion);
    const given = session.takeTheirs();
    if (!given) return;
    const back = visitRef.current; // to the page this text is from, wherever the user is by then
    const undo = toast(t.conflict.replaced, {
      duration: 10_000,
      action: {
        label: t.conflict.undo,
        onClick: () => {
          const result = session.bringBack(given);
          if (result === "newer") toast(t.newerDraft);
          else if (result === "kept") back();
        },
      },
    });
    session.withdraw.givenUp = () => toast.dismiss(undo);
  };
  return { session, ...state, blocker, start, reopen, save, resolve };
}
