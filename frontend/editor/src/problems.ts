// The problems shown at a place in the editor, for actions that work on them.

import { forEachDiagnostic } from "@codemirror/lint";
import type { EditorState } from "@codemirror/state";

export interface ProblemAt {
  from: number;
  to: number;
  message: string;
  severity: string;
}

/** The problems whose range holds `pos`, the most severe first. */
export function problemsAt(state: EditorState, pos: number): ProblemAt[] {
  const found: ProblemAt[] = [];
  forEachDiagnostic(state, (d, from, to) => {
    if (from <= pos && pos <= to) found.push({ from, to, message: d.message, severity: d.severity });
  });
  const rank = (s: string) => (s === "error" ? 0 : s === "warning" ? 1 : 2);
  return found.sort((a, b) => rank(a.severity) - rank(b.severity));
}
