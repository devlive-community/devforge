// The problems shown at a place in the editor, for actions that work on them.

import { forEachDiagnostic } from "@codemirror/lint";
import type { EditorState } from "@codemirror/state";

export interface ProblemAt {
  from: number;
  to: number;
  message: string;
  severity: string;
}

/**
 * The problems of a place: those the cursor is in, else those of its line; with a selection,
 * those that touch it. The most severe first.
 */
export function problemsAt(state: EditorState, { from: start, to: end }: { from: number; to: number }): ProblemAt[] {
  const within = (first: number, last: number) => {
    const found: ProblemAt[] = [];
    forEachDiagnostic(state, (d, from, to) => {
      if (from <= last && first <= to) found.push({ from, to, message: d.message, severity: d.severity });
    });
    const rank = (s: string) => (s === "error" ? 0 : s === "warning" ? 1 : 2);
    return found.sort((a, b) => rank(a.severity) - rank(b.severity));
  };
  const found = within(start, end);
  if (found.length > 0 || start !== end) return found;
  const line = state.doc.lineAt(start);
  return within(line.from, line.to);
}
