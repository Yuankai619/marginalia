import type { EditorView } from "@codemirror/view";

/** Puts `mark` around the selection, or around `fallback` when nothing is selected. */
export function wrap(view: EditorView, mark: string, fallback: string) {
  const { from, to } = view.state.selection.main;
  const selected = view.state.sliceDoc(from, to) || fallback;
  view.dispatch({
    changes: { from, to, insert: `${mark}${selected}${mark}` },
    selection: {
      anchor: from + mark.length,
      head: from + mark.length + selected.length,
    },
  });
  view.focus();
  return true;
}
