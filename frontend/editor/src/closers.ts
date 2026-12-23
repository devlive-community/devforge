// The end a completion wrote after the cursor: `println()` leaves the cursor in its
// parentheses, with `)` or `);` behind it. Typing those goes over them, as with brackets the
// editor closed itself, rather than writing them twice.

import { type EditorState, type Extension, StateField } from "@codemirror/state";
import { EditorView } from "@codemirror/view";

/** Where the end written starts and stops. */
type Range = { from: number; to: number } | null;

const written = StateField.define<Range>({
  create: () => null,
  update(range, tr) {
    const head = tr.state.selection.main.head;
    if (tr.isUserEvent("input.complete") && tr.docChanged) {
      const end = tr.state.sliceDoc(head - 1, head + 2).match(/^\((\);?)/)?.[1];
      return end && tr.state.selection.main.empty ? { from: head, to: head + end.length } : null;
    }
    if (!range) return null;
    const from = tr.changes.mapPos(range.from, 1);
    const to = tr.changes.mapPos(range.to, -1);
    // Changed, or left for another line: it is the user's own now.
    if (to - from !== range.to - range.from) return null;
    if (tr.state.doc.lineAt(head).number !== tr.state.doc.lineAt(from).number) return null;
    // What was gone over is no longer to come.
    return head > from ? (head < to ? { from: head, to } : null) : { from, to };
  },
});

/** Whether typing `text` at the cursor goes over what a completion wrote there. */
export function goesOver(state: EditorState, text: string): boolean {
  const range = state.field(written, false);
  const main = state.selection.main;
  if (!range || !main.empty || main.head !== range.from || text.length !== 1) return false;
  return state.sliceDoc(main.head, main.head + 1) === text;
}

/** Typing the end a completion wrote goes over it. */
export function completionClosers(): Extension {
  return [
    written,
    EditorView.inputHandler.of((view, from, to, text) => {
      const { main } = view.state.selection;
      if (from !== to || from !== main.head || !goesOver(view.state, text)) return false;
      view.dispatch({ selection: { anchor: from + 1 }, userEvent: "input.type", scrollIntoView: true });
      return true;
    }),
  ];
}
