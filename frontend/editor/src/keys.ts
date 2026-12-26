// Keys of another editor's: a plugin's module gets every key pressed in the text before the
// editor does, and changes the text through what it is given here.

import { closeCompletion } from "@codemirror/autocomplete";
import { foldAll, foldCode, indentUnit, toggleFold, unfoldAll, unfoldCode } from "@codemirror/language";
import { type Extension, Prec, StateEffect, StateField } from "@codemirror/state";
import { Decoration, EditorView, type Panel, WidgetType, showPanel } from "@codemirror/view";

/** What the user sees of the keys. */
export interface KeysShown {
  /** Where a block cursor is, on a character, instead of the editor's own; `null` for that. */
  block: number | null;
  /** What the keys are doing, in the user's words, such as the mode. */
  mode: string;
  /** What was pressed or is written of a command so far. */
  line: string;
}

/** An editor as the keys have it. Places are UTF-16 units of the text, lines count from 0. */
export interface KeysEditor {
  text(): string;
  /** The main selection. */
  selection(): { anchor: number; head: number };
  /** Selects, and brings the cursor into view. */
  select(anchor: number, head: number): void;
  /** Replaces all of `edits`, places in the text as it is, and puts the cursor at `head` after. */
  change(edits: readonly { from: number; to: number; insert: string }[], head: number): void;
  /** Whether what is changed from now on, typing included, is undone together. */
  group(on: boolean): void;
  undo(times: number): void;
  redo(times: number): void;
  /**
   * Runs a command of the editor, such as `gotoDeclaration`, `toggleComment` or `rename`;
   * also `fold`, `unfold`, `toggleFold`, `foldAll` and `unfoldAll`.
   */
  run(command: string): void;
  save(): void;
  /** Closes the file's tab. */
  close(): void;
  /** Puts the cursor's line there in the window. */
  scroll(where: "top" | "center" | "bottom"): void;
  /** The first and the last line in sight. */
  page(): { first: number; last: number };
  /** One step of indentation. */
  indent(): string;
  copy(text: string): void;
  /** What is in the clipboard; `null` when it cannot be read. */
  paste(): Promise<string | null>;
  show(shown: KeysShown): void;
}

/** What a module gives for one editor. */
export interface KeysHandler {
  /** A key was pressed; whether that was all there is to it. */
  key(event: KeyboardEvent): boolean;
  /** Whether what is typed goes into the text. */
  typing(): boolean;
  /** The text or the selection changed by something else than a key. */
  moved?(): void;
}

export type AttachKeys = (editor: KeysEditor, settings: Record<string, unknown>) => KeysHandler;

/** What the window does for the keys. */
export interface KeysHost {
  run(command: string): void;
  undo(): void;
  redo(): void;
  save(): void;
  close(): void;
}

let groups = 0;
/** The editor whose changes are undone together now, and their group. */
let held: { view: EditorView; group: string } | null = null;

/** The undo group the keys give the changes of `view`, if any. */
export function keysGroup(view: EditorView | undefined): string | null {
  return held && held.view === view ? held.group : null;
}

const show = StateEffect.define<KeysShown>();

class EndOfLine extends WidgetType {
  override eq(): boolean {
    return true;
  }
  toDOM(): HTMLElement {
    const mark = document.createElement("span");
    mark.className = "cm-df-block";
    mark.textContent = "\u00a0";
    return mark;
  }
}
const onCharacter = Decoration.mark({ class: "cm-df-block" });
const atEnd = Decoration.widget({ widget: new EndOfLine(), side: 1 });

const shown = StateField.define<KeysShown>({
  create: () => ({ block: null, mode: "", line: "" }),
  update(value, transaction) {
    for (const effect of transaction.effects) if (effect.is(show)) return effect.value;
    if (transaction.docChanged && value.block !== null) return { ...value, block: transaction.changes.mapPos(value.block) };
    return value;
  },
  provide: (field) => [
    EditorView.decorations.compute([field, "doc"], (state) => {
      const { block } = state.field(field);
      if (block === null || block > state.doc.length) return Decoration.none;
      const line = state.doc.lineAt(block);
      if (block === line.to) return Decoration.set(atEnd.range(block));
      const wide = (state.doc.sliceString(block, block + 2).codePointAt(0) ?? 0) > 0xffff;
      return Decoration.set(onCharacter.range(block, block + (wide ? 2 : 1)));
    }),
    EditorView.editorAttributes.compute([field], (state) => {
      const classes: Record<string, string> = state.field(field).block === null ? {} : { class: "cm-df-blocked" };
      return classes;
    }),
  ],
});

/** The line under the text: always there, so nothing jumps when a command is typed. */
function panel(view: EditorView): Panel {
  const dom = document.createElement("div");
  dom.className = "cm-df-keys";
  const mode = dom.appendChild(document.createElement("span"));
  mode.setAttribute("role", "status");
  const line = dom.appendChild(document.createElement("span"));
  line.className = "cm-df-keys-line";
  const write = () => {
    const now = view.state.field(shown);
    if (mode.textContent !== now.mode) mode.textContent = now.mode;
    if (line.textContent !== now.line) line.textContent = now.line;
  };
  write();
  return { dom, update: write };
}

const look = EditorView.theme({
  ".cm-df-keys": {
    display: "flex",
    gap: "16px",
    height: "22px",
    alignItems: "center",
    padding: "0 12px",
    fontSize: "12px",
    fontFamily: "var(--font-mono)",
    color: "var(--df-fg-muted)",
    backgroundColor: "var(--df-surface)",
    whiteSpace: "pre",
    overflow: "hidden",
  },
  ".cm-df-keys-line": { color: "var(--df-fg)" },
  "&.cm-df-blocked .cm-cursorLayer": { display: "none" },
  "&.cm-df-blocked .cm-content": { caretColor: "transparent" },
  ".cm-df-block": { outline: "1px solid var(--df-fg-muted)", outlineOffset: "-1px" },
  "&.cm-focused .cm-df-block": { outline: "none", backgroundColor: "var(--df-fg)", color: "var(--df-surface)" },
  "&.cm-focused .cm-df-block *": { color: "var(--df-surface)" },
});

const FOLDS = { fold: foldCode, unfold: unfoldCode, toggleFold, foldAll, unfoldAll };

/** The keys of `attach` for `view`: what the editor is given, and how to take them away. */
export function keysFor(
  view: EditorView,
  attach: AttachKeys,
  settings: Record<string, unknown>,
  host: KeysHost,
  onError: (reason: unknown) => void,
): { extension: Extension; start(): void; stop(): void } {
  let handler: KeysHandler | null = null;
  /** The keys are changing the text or the selection themselves. */
  let own = false;
  /** What was undone comes from the core later; the cursor goes where it changed the text. */
  let undone = false;
  let text: { doc: unknown; text: string } | null = null;

  const editor: KeysEditor = {
    text() {
      const { doc } = view.state;
      if (text?.doc !== doc) text = { doc, text: doc.toString() };
      return text.text;
    },
    selection() {
      const { anchor, head } = view.state.selection.main;
      return { anchor, head };
    },
    select(anchor, head) {
      const most = view.state.doc.length;
      const at = (place: number) => Math.max(0, Math.min(place, most));
      view.dispatch({ selection: { anchor: at(anchor), head: at(head) }, scrollIntoView: true });
    },
    change(edits, head) {
      if (view.state.readOnly || edits.length === 0) return;
      const changes = view.state.changes(edits.map(({ from, to, insert }) => ({ from, to, insert })));
      const cursor = Math.max(0, Math.min(head, changes.newLength));
      view.dispatch({ changes, selection: { anchor: cursor }, scrollIntoView: true, userEvent: "input.keys" });
    },
    group(on) {
      if (on) held ??= { view, group: `keys:${(groups += 1)}` };
      else if (held?.view === view) held = null;
    },
    undo(times) {
      undone = true;
      for (let n = 0; n < times; n += 1) host.undo();
    },
    redo(times) {
      undone = true;
      for (let n = 0; n < times; n += 1) host.redo();
    },
    run(command) {
      if (Object.hasOwn(FOLDS, command)) FOLDS[command as keyof typeof FOLDS](view);
      else host.run(command);
    },
    save: host.save,
    close: host.close,
    scroll(where) {
      const y = ({ top: "start", center: "center", bottom: "end" } as const)[where];
      view.dispatch({ effects: EditorView.scrollIntoView(view.state.selection.main.head, { y }) });
    },
    page() {
      const { doc } = view.state;
      const top = view.scrollDOM.scrollTop;
      const line = (height: number) => doc.lineAt(view.lineBlockAtHeight(height).from).number - 1;
      const first = line(top + view.defaultLineHeight / 2);
      return { first, last: Math.max(first, line(top + view.scrollDOM.clientHeight - view.defaultLineHeight)) };
    },
    indent: () => view.state.facet(indentUnit),
    copy: (value) => void navigator.clipboard.writeText(value).catch(onError),
    paste: () => navigator.clipboard.readText().catch((reason: unknown) => (onError(reason), null)),
    show(value) {
      view.dispatch({ effects: show.of(value) });
    },
  };

  const does = <T,>(work: () => T, otherwise: T): T => {
    const before = own;
    own = true;
    try {
      return work();
    } catch (reason) {
      onError(reason);
      return otherwise;
    } finally {
      own = before;
    }
  };

  const extension = [
    shown,
    showPanel.of(panel),
    look,
    Prec.highest([
      EditorView.domEventHandlers({
        keydown(event) {
          if (!handler || event.isComposing) return false;
          if (!does(() => handler?.key(event) ?? false, false)) return false;
          closeCompletion(view);
          event.preventDefault();
          event.stopPropagation();
          return true;
        },
      }),
      // What an input method or a drop would put in while keys are commands.
      EditorView.inputHandler.of(() => handler !== null && !handler.typing()),
    ]),
    EditorView.updateListener.of((update) => {
      if (own || !handler || !(update.docChanged || update.selectionSet)) return;
      does(() => {
        if (undone && update.docChanged) {
          undone = false;
          let first = -1;
          update.changes.iterChangedRanges((_fromA, _toA, fromB) => {
            if (first < 0) first = fromB;
          });
          editor.select(first, first);
        }
        handler?.moved?.();
      }, undefined);
    }),
  ];
  return {
    extension,
    start: () => does(() => void (handler = attach(editor, settings)), undefined),
    stop() {
      handler = null;
      editor.group(false);
    },
  };
}
