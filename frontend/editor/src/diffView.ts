// Two texts side by side with what changed between them marked: the left one as it was, the
// right one as it is. Both are read-only; unchanged stretches are folded away.

import { MergeView } from "@codemirror/merge";
import { EditorState, type Extension } from "@codemirror/state";
import { EditorView, highlightSpecialChars, lineNumbers } from "@codemirror/view";

import { theme } from "./editor.ts";

/** Colors of the changed lines and characters, from the design tokens. */
const diffTheme = EditorView.theme({
  "&.cm-merge-a .cm-changedLine, .cm-deletedChunk": { backgroundColor: "var(--df-danger-soft)" },
  "&.cm-merge-b .cm-changedLine, .cm-inlineChangedLine": { backgroundColor: "var(--df-success-soft)" },
  "&.cm-merge-a .cm-changedText, .cm-deletedChunk .cm-deletedText": {
    background: "color-mix(in srgb, var(--df-danger) 30%, transparent)",
  },
  "&.cm-merge-b .cm-changedText": { background: "color-mix(in srgb, var(--df-success) 30%, transparent)" },
  ".cm-collapsedLines": {
    color: "var(--df-fg-muted)",
    backgroundColor: "var(--df-hover)",
    fontFamily: "var(--font-sans)",
    fontSize: "12px",
  },
});

function readOnly(unchanged: string): Extension[] {
  return [
    EditorState.phrases.of({ "$ unchanged lines": unchanged }),
    EditorState.readOnly.of(true),
    EditorView.editable.of(false),
    lineNumbers(),
    highlightSpecialChars(),
    theme,
    diffTheme,
  ];
}

/** A diff view in `parent`. */
export interface DiffView {
  /** How many stretches differ. */
  readonly chunks: number;
  destroy(): void;
}

/**
 * Shows `before` (left) and `after` (right) in `parent`. `unchanged` is what a folded stretch
 * says, with `$` where the number of its lines goes.
 */
export function createDiffView(parent: HTMLElement, before: string, after: string, unchanged: string): DiffView {
  const view = new MergeView({
    parent,
    a: { doc: before, extensions: readOnly(unchanged) },
    b: { doc: after, extensions: readOnly(unchanged) },
    highlightChanges: true,
    gutter: true,
    collapseUnchanged: { margin: 3, minSize: 6 },
  });
  return {
    chunks: view.chunks.length,
    destroy: () => view.destroy(),
  };
}
