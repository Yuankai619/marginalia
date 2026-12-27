// Placeholders of uploading images inside the editor: one piece that cannot be cut through, and never left behind.
import { redo, undo } from "@codemirror/commands";
import { EditorState, RangeSet, Transaction } from "@codemirror/state";
import {
  type Command,
  Decoration,
  EditorView,
  type KeyBinding,
} from "@codemirror/view";
import type { Originals } from "@/lib/drafts";

type Range = { from: number; to: number };
/** Every place `markers` appear, in document order. */
function find(state: EditorState, markers: Iterable<string>): Range[] {
  const text = state.doc.toString();
  const found: Range[] = [];
  for (const marker of markers)
    for (
      let from = text.indexOf(marker);
      from >= 0;
      from = text.indexOf(marker, from + marker.length)
    )
      found.push({ from, to: from + marker.length });
  return found.sort((a, b) => a.from - b.from);
}

/** `range`, not ending inside a placeholder: a selection takes all of it, a cursor goes behind it. */
export function wholePlaceholders(
  state: EditorState,
  originals: Originals,
  { from, to }: Range,
): Range {
  for (const place of find(state, originals.keys()))
    if (from === to) {
      if (place.from < from && from < place.to)
        return { from: place.to, to: place.to };
    } else if (place.from < to && from < place.to) {
      from = Math.min(from, place.from);
      to = Math.max(to, place.to);
    }
  return { from, to };
}

/** A placeholder is deleted or replaced as a whole or not at all: half of one can no longer be filled, and the text it
 * stands for would be lost. */
export const keepPlaceholdersWhole = (originals: Originals) => {
  const mark = Decoration.mark({});
  return [
    EditorState.changeFilter.of((transaction) => {
      if (!originals.size) return true;
      const cut: number[] = [];
      for (const { from, to } of find(
        transaction.startState,
        originals.keys(),
      )) {
        let through = false;
        transaction.changes.iterChangedRanges((start, end) => {
          through ||= start < to && end > from && !(start <= from && end >= to);
        });
        if (through) cut.push(from, to);
      }
      return cut.length ? cut : true;
    }),
    EditorView.atomicRanges.of((view) =>
      originals.size
        ? RangeSet.of(
            find(view.state, originals.keys()).map(({ from, to }) =>
              mark.range(from, to),
            ),
          )
        : RangeSet.empty,
    ),
  ];
};

/** Puts the result of an upload where its placeholder is by now, if it still is anywhere. */
export function fillPlaceholder(
  editor: EditorView,
  marker: string,
  text: string,
  select?: { at: number; length: number },
) {
  const places = find(editor.state, [marker]);
  if (!places.length) return;
  const start = places[0].from + (select?.at ?? 0);
  editor.dispatch({
    changes: places.map((place) => ({ ...place, insert: text })),
    selection: select && { anchor: start, head: start + select.length },
  });
}

/** Fills placeholders that came back after their upload had ended. */
export function fillEnded(
  editor: EditorView,
  ended: ReadonlyMap<string, string>,
) {
  if (!ended.size) return;
  const changes = [...ended].flatMap(([marker, insert]) =>
    find(editor.state, [marker]).map((place) => ({ ...place, insert })),
  );
  if (changes.length)
    editor.dispatch({
      changes,
      annotations: Transaction.addToHistory.of(false),
    });
}

/** Undo and redo that do not stop at a placeholder whose upload has ended. */
export function historyKeysPast(
  ended: ReadonlyMap<string, string>,
): KeyBinding[] {
  const past =
    (step: Command): Command =>
    (view) => {
      if (!step(view)) return false;
      while (find(view.state, ended.keys()).length && step(view));
      return true;
    };
  return [
    { key: "Mod-z", run: past(undo), preventDefault: true },
    { key: "Mod-Shift-z", run: past(redo), preventDefault: true },
    { key: "Mod-y", run: past(redo), preventDefault: true },
  ];
}
