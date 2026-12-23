// The end a completion wrote after the cursor: `println()` leaves the cursor in its
// parentheses, with `)` or `);` behind it. Typing those goes over them, as with brackets the
// editor closed itself, rather than writing them twice.

import { type EditorState, type Extension, StateField } from "@codemirror/state";
import { EditorView } from "@codemirror/view";

/** Where an end written starts and stops. */
interface Range {
  from: number;
  to: number;
}

/** The ends still to come, the innermost last: an argument may be completed as well. */
const written = StateField.define<Range[]>({
  create: () => [],
  update(ranges, tr) {
    if (ranges.length === 0 && !tr.isUserEvent("input.complete")) return ranges;
    const { main } = tr.state.selection;
    const line = tr.state.doc.lineAt(main.head);
    const kept = ranges.flatMap((range): Range[] => {
      const from = tr.changes.mapPos(range.from, 1);
      const to = tr.changes.mapPos(range.to, -1);
      // Changed, left for another line or gone over: it is the user's own now.
      if (to - from !== range.to - range.from || from < line.from || to > line.to || main.head >= to) return [];
      return [{ from: Math.max(from, main.head), to }];
    });
    if (tr.isUserEvent("input.complete") && tr.docChanged && main.empty) {
      const end = tr.state.sliceDoc(main.head - 1, main.head + 2).match(/^\((\);?)/)?.[1];
      if (end) kept.push({ from: main.head, to: main.head + end.length });
    }
    return kept;
  },
});

/** Whether typing `text` at the cursor goes over what a completion wrote there. */
export function goesOver(state: EditorState, text: string): boolean {
  const range = state.field(written, false)?.at(-1);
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
