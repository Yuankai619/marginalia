// Placeholders of uploading images inside the editor: one piece that cannot be cut through, and never left behind.
import {
  isolateHistory,
  redo,
  redoDepth,
  undo,
  undoDepth,
} from "@codemirror/commands";
import {
  type ChangeSet,
  EditorState,
  RangeSet,
  type StateCommand,
  type Text,
  Transaction,
} from "@codemirror/state";
import { Decoration, EditorView } from "@codemirror/view";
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

/** The document with `marker` filled in, now and in the history: an undo or redo that passes the insertion of the
 * placeholder finds the image there instead, and whatever was typed meanwhile keeps its own steps. The history cannot
 * be edited, so it is taken back to before the placeholder and done again with the image. */
export function filled(state: EditorState, marker: string, text: string) {
  const steps: Transaction[] = [];
  const take = (step: Transaction) => {
    steps.push(step);
    state = step.state;
  };
  const fill = () =>
    state.changes(
      find(state, [marker]).map((place) => ({ ...place, insert: text })),
    );
  const has = () => find(state, [marker]).length > 0;
  const run = (command: StateCommand) => command({ state, dispatch: take });
  let undone = 0;
  let skipped = 0;
  while (redoDepth(state) && run(redo)) undone++;
  const again: { prev: Text; change: ChangeSet; after: EditorState }[] = [];
  let present = has();
  for (let back = 0; (back < undone || present) && undoDepth(state); back++) {
    const after = state;
    if (!run(undo)) break;
    const change = steps[steps.length - 1].changes.invert(after.doc);
    again.unshift({ prev: state.doc, change, after });
    present = has();
  }
  // Only when the insertion itself is no longer in the history.
  let before = fill();
  if (!before.empty)
    take(
      state.update({
        changes: before,
        annotations: Transaction.addToHistory.of(false),
        filter: false,
      }),
    );
  for (const [index, { prev, change, after }] of again.entries()) {
    const next = after.changes(
      find(after, [marker]).map((place) => ({ ...place, insert: text })),
    );
    const doc = next.apply(after.doc);
    // An upload that failed left the text as it was: nothing to undo.
    if (doc.eq(state.doc)) {
      if (index >= again.length - undone) skipped++;
      before = next;
      continue;
    }
    const beside = change.map(before);
    take(
      state.update({
        changes: beside.apply(state.doc).eq(doc)
          ? beside
          : before.invert(prev).compose(change).compose(next),
        selection: after.selection.map(next),
        annotations: isolateHistory.of("full"),
        filter: false,
      }),
    );
    before = next;
  }
  for (let left = undone - skipped; left > 0; left--) run(undo);
  return { state, steps };
}

/** Puts the result of an upload where its placeholder is by now, if it still is anywhere, and returns where that ends.
 * `caption` (a part of `text`) is selected to be typed over, unless the user has gone on writing somewhere else. */
export function fillPlaceholder(
  editor: EditorView,
  marker: string,
  text: string,
  caption?: { at: number; length: number },
) {
  const [place] = find(editor.state, [marker]);
  if (!place) return null;
  const { main } = editor.state.selection;
  const waiting = main.empty && main.head === place.to;
  const start = place.from + (caption?.at ?? 0);
  const fill = editor.state.changes(
    find(editor.state, [marker]).map((at) => ({ ...at, insert: text })),
  );
  const { state, steps } = filled(editor.state, marker, text);
  editor.dispatch([
    ...steps,
    state.update({
      selection:
        caption && waiting
          ? { anchor: start, head: start + caption.length }
          : editor.state.selection.map(fill),
      // Going through the history would scroll to where each step was.
      effects: editor.scrollSnapshot().map(fill) ?? [],
    }),
  ]);
  return place.from + text.length;
}

/** Fills placeholders that undo, redo or a paste brought back after their upload had ended. */
export function fillEnded(
  editor: EditorView,
  ended: ReadonlyMap<string, string>,
) {
  for (const [marker, text] of ended) fillPlaceholder(editor, marker, text);
}

/** Text being composed (Chinese input) is not touched: the browser would drop it. */
export async function composed(editor: EditorView) {
  while (editor.composing)
    await new Promise((resolve) => setTimeout(resolve, 50));
}
