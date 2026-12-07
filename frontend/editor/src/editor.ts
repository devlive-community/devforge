// The editor view: CodeMirror showing a document the core owns. Typing applies at once and is
// handed to a DocumentSync; undo, redo and save are the core's, so the view keeps no history.

import { closeBrackets, closeBracketsKeymap } from "@codemirror/autocomplete";
import { defaultKeymap, indentWithTab } from "@codemirror/commands";
import { bracketMatching, indentOnInput } from "@codemirror/language";
import { highlightSelectionMatches, searchKeymap } from "@codemirror/search";
import { Annotation, ChangeSet, EditorState, type Extension, Transaction } from "@codemirror/state";
import {
  EditorView,
  crosshairCursor,
  drawSelection,
  dropCursor,
  highlightActiveLine,
  highlightActiveLineGutter,
  highlightSpecialChars,
  keymap,
  lineNumbers,
  rectangularSelection,
} from "@codemirror/view";

import { DocumentSync, type SyncChannel } from "./sync.ts";

/** Marks transactions that come from the core, so they are not sent back. */
const fromCore = Annotation.define<boolean>();

/** Consecutive typing within this many milliseconds undoes as one step. */
const GROUP_PAUSE_MS = 1200;

export interface EditorOptions {
  /** This window's label. */
  me: string;
  text: string;
  version: number;
  channel: SyncChannel;
  undo(): void;
  redo(): void;
  save(): void;
  onError?: (reason: unknown) => void;
}

export interface Editor {
  view: EditorView;
  sync: DocumentSync;
  destroy(): void;
}

/** Colors and metrics from the design tokens, so the editor follows the theme. */
const theme = EditorView.theme({
  "&": {
    height: "100%",
    color: "var(--df-fg)",
    backgroundColor: "var(--df-surface)",
    fontSize: "13px",
  },
  "&.cm-focused": { outline: "none" },
  ".cm-scroller": {
    fontFamily: "var(--font-mono)",
    lineHeight: "1.6",
  },
  ".cm-content": { caretColor: "var(--df-fg)", padding: "6px 0" },
  ".cm-cursor, .cm-dropCursor": { borderLeftColor: "var(--df-fg)" },
  "&.cm-focused > .cm-scroller > .cm-selectionLayer .cm-selectionBackground, .cm-selectionBackground, ::selection":
    { backgroundColor: "var(--df-primary-soft)" },
  ".cm-gutters": {
    backgroundColor: "var(--df-surface)",
    color: "var(--df-fg-subtle)",
    border: "none",
  },
  ".cm-lineNumbers .cm-gutterElement": { padding: "0 12px 0 16px" },
  ".cm-activeLine": { backgroundColor: "var(--df-hover)" },
  ".cm-activeLineGutter": { backgroundColor: "var(--df-hover)", color: "var(--df-fg-muted)" },
  "&.cm-focused .cm-matchingBracket": { backgroundColor: "var(--df-active)", outline: "1px solid var(--df-border-strong)" },
  ".cm-selectionMatch": { backgroundColor: "var(--df-active)" },
  ".cm-searchMatch": { backgroundColor: "var(--df-warning-soft)" },
  ".cm-panels": { backgroundColor: "var(--df-surface-2)", color: "var(--df-fg)", borderColor: "var(--df-border)" },
});

/** The undo group of a transaction: typing and deleting group by pauses, the rest stands alone. */
function grouper(): (transaction: Transaction) => string | null {
  let last = 0;
  let kind = "";
  let counter = 0;
  return (transaction) => {
    const now = Date.now();
    const current = transaction.isUserEvent("input.type")
      ? "input"
      : transaction.isUserEvent("delete")
        ? "delete"
        : null;
    if (current === null) {
      kind = "";
      return null;
    }
    if (current !== kind || now - last > GROUP_PAUSE_MS) counter += 1;
    kind = current;
    last = now;
    return `${current}:${counter}`;
  };
}

export function createEditor(parent: HTMLElement, options: EditorOptions): Editor {
  let view: EditorView | undefined;
  const sync = new DocumentSync({
    me: options.me,
    version: options.version,
    channel: options.channel,
    onError: options.onError ?? (() => {}),
    view: {
      apply(changes: ChangeSet) {
        view?.dispatch({ changes, annotations: [fromCore.of(true), Transaction.addToHistory.of(false)] });
      },
      reset(text: string) {
        if (!view) return;
        view.dispatch({
          changes: { from: 0, to: view.state.doc.length, insert: text },
          annotations: [fromCore.of(true)],
        });
      },
      length() {
        return view?.state.doc.length ?? 0;
      },
    },
  });
  const group = grouper();

  const extensions: Extension[] = [
    lineNumbers(),
    highlightActiveLineGutter(),
    highlightSpecialChars(),
    drawSelection(),
    dropCursor(),
    EditorState.allowMultipleSelections.of(true),
    indentOnInput(),
    bracketMatching(),
    closeBrackets(),
    rectangularSelection(),
    crosshairCursor(),
    highlightActiveLine(),
    highlightSelectionMatches(),
    keymap.of([
      { key: "Mod-z", run: () => (options.undo(), true), preventDefault: true },
      { key: "Mod-Shift-z", run: () => (options.redo(), true), preventDefault: true },
      { key: "Mod-y", run: () => (options.redo(), true), preventDefault: true },
      { key: "Mod-s", run: () => (options.save(), true), preventDefault: true },
      ...closeBracketsKeymap,
      ...searchKeymap,
      ...defaultKeymap,
      indentWithTab,
    ]),
    theme,
    EditorView.updateListener.of((update) => {
      for (const transaction of update.transactions) {
        if (transaction.docChanged && !transaction.annotation(fromCore)) {
          sync.local(transaction.changes, group(transaction));
        }
      }
    }),
  ];

  view = new EditorView({
    parent,
    state: EditorState.create({ doc: options.text, extensions }),
  });

  return {
    view,
    sync,
    destroy() {
      sync.dispose();
      view?.destroy();
    },
  };
}
