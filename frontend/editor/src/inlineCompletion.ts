// Inline completions: text suggested at the cursor, shown in gray after it until the user takes
// it (Tab, or a word at a time with Mod-ArrowRight), turns it down (Escape) or types something
// else. Typing what it begins with keeps the rest. It is asked once typing pauses, and never
// while the completion popup is open, which has the keys first.
//
// A suggestion may also be an edit elsewhere, such as the next place to change after the last
// edit: the text it replaces is struck through and the new text shown beside it. Tab goes there
// first when the cursor is on another line, then makes the edit (and asks for the next one);
// Escape, or any other change of the text, turns it down.

import { completionStatus } from "@codemirror/autocomplete";
import { type ChangeDesc, type ChangeSet, type EditorState, type Extension, Prec, StateEffect, StateField } from "@codemirror/state";
import { Decoration, type DecorationSet, EditorView, keymap, ViewPlugin, type ViewUpdate, WidgetType } from "@codemirror/view";


import { outdated } from "./outdated.ts";

/** What inline completions need of the page. */
export interface InlineSource {
  /** Whether to ask at all. */
  enabled(): boolean;
  /**
   * The suggestion at `pos` (UTF-16) of `version`, or null; `signal` aborts once it is no
   * longer wanted.
   */
  ask(version: number, pos: number, signal: AbortSignal): Promise<Suggested | null>;
  /** The version the core has of the editor's text once it caught up, or null. */
  settled(): Promise<number | null>;
  /** The version the editor's text is at. */
  version(): number;
}

/** A suggestion as asked: `text` at the cursor, or in place of `from`..`to` when they are given. */
export interface Suggested {
  text: string;
  from?: number;
  to?: number;
}

/** An edit suggested elsewhere: `text` replaces `from`..`to`. */
export interface NextEdit {
  from: number;
  to: number;
  text: string;
}

/**
 * How `suggested`, asked at `pos` of a text `length` long, is shown: as text at the cursor, as
 * an edit elsewhere, or not at all (an edit that changes nothing or does not fit the text).
 */
export function placeSuggestion(suggested: Suggested, pos: number, length: number): { ghost: Ghost } | { edit: NextEdit } | null {
  const { text, from, to } = suggested;
  if (from === undefined || to === undefined) return text ? { ghost: { pos, text } } : null;
  if (from < 0 || from > to || to > length) return null;
  if (from === to && from === pos) return text ? { ghost: { pos, text } } : null;
  if (from === to && !text) return null;
  return { edit: { from, to, text } };
}

/** The suggestion shown: `text` goes at `pos`. */
export interface Ghost {
  pos: number;
  text: string;
}

const setGhost = StateEffect.define<Ghost | null>();
const setEdit = StateEffect.define<NextEdit | null>();
/** Marks the transaction that made a suggested edit, after which the next one is asked. */
const madeEdit = StateEffect.define<null>();

/**
 * What becomes of `ghost` after `changes`: typing what it begins with at its place keeps the
 * rest, anything else takes it away.
 */
export function advanceGhost(ghost: Ghost, changes: ChangeDesc, inserted: string | null): Ghost | null {
  if (inserted === null) return null;
  let only = true;
  let at = -1;
  changes.iterChangedRanges((fromA, toA) => {
    if (at !== -1 || fromA !== toA) only = false;
    at = fromA;
  });
  if (!only || at !== ghost.pos || !ghost.text.startsWith(inserted) || inserted.length === 0) return null;
  const rest = ghost.text.slice(inserted.length);
  return rest ? { pos: ghost.pos + inserted.length, text: rest } : null;
}

/** How much of `text` a word at a time takes: leading spaces, then a word or one other sign. */
export function nextWordLength(text: string): number {
  const match = /^\s*(?:[\p{L}\p{N}_$]+|[^\s\p{L}\p{N}_$])/u.exec(text);
  return match ? match[0].length : text.length;
}

/** The text `changes` insert, when they are one change. */
function typed(changes: ChangeSet): string | null {
  let text: string | null = null;
  let count = 0;
  changes.iterChanges((_fromA, _toA, _fromB, _toB, inserted) => {
    count += 1;
    text = inserted.toString();
  });
  return count === 1 ? text : null;
}

const ghostField = StateField.define<Ghost | null>({
  create: () => null,
  update(ghost, tr) {
    for (const effect of tr.effects) if (effect.is(setGhost)) return effect.value;
    if (!ghost) return null;
    // The popup has the keys: the suggestion would only be in the way.
    if (completionStatus(tr.state) !== null) return null;
    let next: Ghost | null = ghost;
    if (tr.docChanged) next = advanceGhost(ghost, tr.changes, typed(tr.changes));
    if (!next) return null;
    const main = tr.state.selection.main;
    return tr.state.selection.ranges.length === 1 && main.empty && main.head === next.pos ? next : null;
  },
  provide: (field) =>
    EditorView.decorations.from(field, (ghost): DecorationSet =>
      ghost ? Decoration.set([Decoration.widget({ widget: new GhostWidget(ghost.text), side: 1 }).range(ghost.pos)]) : Decoration.none,
    ),
});

class GhostWidget extends WidgetType {
  readonly text: string;
  constructor(text: string) {
    super();
    this.text = text;
  }
  override eq(other: GhostWidget): boolean {
    return other.text === this.text;
  }
  toDOM(): HTMLElement {
    const dom = document.createElement("span");
    dom.className = "cm-df-ghost";
    dom.textContent = this.text;
    return dom;
  }
  override ignoreEvent(): boolean {
    return false;
  }
}

class NewTextWidget extends WidgetType {
  readonly text: string;
  constructor(text: string) {
    super();
    this.text = text;
  }
  override eq(other: NewTextWidget): boolean {
    return other.text === this.text;
  }
  toDOM(): HTMLElement {
    const dom = document.createElement("span");
    dom.className = "cm-df-edit-new";
    dom.textContent = this.text;
    return dom;
  }
}

class TabHintWidget extends WidgetType {
  override eq(): boolean {
    return true;
  }
  toDOM(): HTMLElement {
    const dom = document.createElement("span");
    dom.className = "cm-df-edit-hint";
    dom.textContent = "Tab \u21e5";
    return dom;
  }
}

const editField = StateField.define<NextEdit | null>({
  create: () => null,
  update(edit, tr) {
    for (const effect of tr.effects) if (effect.is(setEdit)) return effect.value;
    if (!edit || tr.docChanged || completionStatus(tr.state) !== null) return null;
    return edit;
  },
  provide: (field) =>
    EditorView.decorations.from(field, (edit): DecorationSet => {
      if (!edit) return Decoration.none;
      const marks = [];
      if (edit.from < edit.to) marks.push(Decoration.mark({ class: "cm-df-edit-old" }).range(edit.from, edit.to));
      if (edit.text) marks.push(Decoration.widget({ widget: new NewTextWidget(edit.text), side: 1 }).range(edit.to));
      marks.push(Decoration.widget({ widget: new TabHintWidget(), side: 2 }).range(edit.to));
      return Decoration.set(marks, true);
    }),
});

/** The edit suggested elsewhere, if any. */
export function nextEdit(state: EditorState): NextEdit | null {
  return state.field(editField, false) ?? null;
}

/**
 * Goes to the suggested edit when the cursor is on another line, else makes it; false when
 * none is suggested.
 */
export const takeNextEdit = (view: EditorView): boolean => {
  const edit = nextEdit(view.state);
  if (!edit) return false;
  const doc = view.state.doc;
  const head = view.state.selection.main.head;
  const here = doc.lineAt(head).number;
  if (here < doc.lineAt(edit.from).number || here > doc.lineAt(edit.to).number) {
    view.dispatch({ selection: { anchor: edit.from }, scrollIntoView: true });
    return true;
  }
  view.dispatch({
    changes: { from: edit.from, to: edit.to, insert: edit.text },
    selection: { anchor: edit.from + edit.text.length },
    effects: madeEdit.of(null),
    userEvent: "input.complete",
    scrollIntoView: true,
  });
  return true;
};

/** Turns the suggested edit down; false when there is none. */
const rejectNextEdit = (view: EditorView): boolean => {
  if (!nextEdit(view.state)) return false;
  view.dispatch({ effects: setEdit.of(null) });
  return true;
};

/** The suggestion the editor shows, if any. */
export function inlineSuggestion(state: EditorState): Ghost | null {
  return state.field(ghostField, false) ?? null;
}

function take(view: EditorView, length: (text: string) => number): boolean {
  const ghost = inlineSuggestion(view.state);
  if (!ghost) return false;
  const insert = ghost.text.slice(0, length(ghost.text));
  view.dispatch({
    changes: { from: ghost.pos, insert },
    selection: { anchor: ghost.pos + insert.length },
    userEvent: "input.complete",
    scrollIntoView: true,
  });
  return true;
}

/** Takes the whole suggestion; false when there is none. */
export const acceptInlineSuggestion = (view: EditorView): boolean => take(view, (text) => text.length);

/** Takes the suggestion's next word; false when there is none. */
export const acceptInlineWord = (view: EditorView): boolean => take(view, nextWordLength);

/** Turns the suggestion down; false when there is none. */
export const rejectInlineSuggestion = (view: EditorView): boolean => {
  if (!inlineSuggestion(view.state)) return false;
  view.dispatch({ effects: setGhost.of(null) });
  return true;
};

/** How long typing pauses before a suggestion is asked. */
const PAUSE_MS = 350;

/** Inline completions from `source`; `onError` hears what failed. */
export function inlineCompletion(source: InlineSource, onError: (reason: unknown) => void): Extension {
  const asker = ViewPlugin.fromClass(
    class {
      timer: ReturnType<typeof setTimeout> | undefined;
      asking: AbortController | null = null;
      /** A suggestion the completion popup, or the wait for it, is in the way of. */
      waiting = false;
      readonly view: EditorView;
      constructor(view: EditorView) {
        this.view = view;
      }
      update(update: ViewUpdate) {
        const typedHere = update.transactions.some(
          (tr) => tr.isUserEvent("input.type") || tr.isUserEvent("delete") || tr.effects.some((e) => e.is(madeEdit)),
        );
        if (!update.docChanged && !update.selectionSet) {
          // The popup had nothing, or was closed: now there is room for a suggestion.
          if (this.waiting && completionStatus(update.state) === null) {
            this.waiting = false;
            this.timer = setTimeout(() => this.ask(), 0);
          }
          return;
        }
        // Going to a suggested edit keeps it, and the question that found it.
        if (!update.docChanged && nextEdit(update.state)) return;
        this.stop();
        // A suggestion still shown (typed through) needs no new one.
        if (typedHere && !inlineSuggestion(update.state)) this.timer = setTimeout(() => this.ask(), PAUSE_MS);
      }
      stop() {
        clearTimeout(this.timer);
        this.asking?.abort();
        this.asking = null;
        this.waiting = false;
      }
      ask() {
        const state = this.view.state;
        const main = state.selection.main;
        if (!source.enabled() || state.selection.ranges.length !== 1 || !main.empty) return;
        if (state.readOnly) return;
        if (completionStatus(state) !== null) {
          this.waiting = true;
          return;
        }
        const asking = new AbortController();
        this.asking = asking;
        const doc = state.doc;
        const pos = main.head;
        void (async () => {
          const version = await source.settled();
          if (version === null || asking.signal.aborted) return;
          const suggested = await source.ask(version, pos, asking.signal);
          const now = this.view.state;
          // The text or the cursor moved on: this suggestion is for a place that is gone.
          if (asking.signal.aborted || !suggested || now.doc !== doc || now.selection.main.head !== pos) return;
          if (completionStatus(now) !== null) {
            this.waiting = true;
            return;
          }
          const placed = placeSuggestion(suggested, pos, doc.length);
          if (!placed) return;
          this.view.dispatch({ effects: "ghost" in placed ? setGhost.of(placed.ghost) : setEdit.of(placed.edit) });
        })().catch((reason: unknown) => {
          if (!asking.signal.aborted && !outdated(reason)) onError(reason);
        });
      }
      destroy() {
        this.stop();
      }
    },
  );
  return [
    ghostField,
    editField,
    asker,
    // Before Tab's indenting and templates, and Escape's other uses; each passes when nothing
    // is suggested.
    Prec.highest(
      keymap.of([
        { key: "Tab", run: (view) => acceptInlineSuggestion(view) || takeNextEdit(view) },
        { key: "Mod-ArrowRight", run: acceptInlineWord },
        { key: "Escape", run: (view) => rejectInlineSuggestion(view) || rejectNextEdit(view) },
      ]),
    ),
  ];
}
