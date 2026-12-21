// Inline completions: text suggested at the cursor, shown in gray after it until the user takes
// it (Tab, or a word at a time with Mod-ArrowRight), turns it down (Escape) or types something
// else. Typing what it begins with keeps the rest. It is asked once typing pauses, and never
// while the completion popup is open, which has the keys first.

import { completionStatus } from "@codemirror/autocomplete";
import { type ChangeDesc, type ChangeSet, type EditorState, type Extension, Prec, StateEffect, StateField } from "@codemirror/state";
import { Decoration, type DecorationSet, EditorView, keymap, ViewPlugin, type ViewUpdate, WidgetType } from "@codemirror/view";

/** What inline completions need of the page. */
export interface InlineSource {
  /** Whether to ask at all. */
  enabled(): boolean;
  /**
   * The suggestion at `pos` (UTF-16) of `version`, or null; `signal` aborts once it is no
   * longer wanted.
   */
  ask(version: number, pos: number, signal: AbortSignal): Promise<string | null>;
  /** The version the core has of the editor's text once it caught up, or null. */
  settled(): Promise<number | null>;
  /** The version the editor's text is at. */
  version(): number;
}

/** The suggestion shown: `text` goes at `pos`. */
export interface Ghost {
  pos: number;
  text: string;
}

const setGhost = StateEffect.define<Ghost | null>();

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
      readonly view: EditorView;
      constructor(view: EditorView) {
        this.view = view;
      }
      update(update: ViewUpdate) {
        const typedHere = update.transactions.some((tr) => tr.isUserEvent("input.type") || tr.isUserEvent("delete"));
        if (!update.docChanged && !update.selectionSet) return;
        this.stop();
        // A suggestion still shown (typed through) needs no new one.
        if (typedHere && !inlineSuggestion(update.state)) this.timer = setTimeout(() => this.ask(), PAUSE_MS);
      }
      stop() {
        clearTimeout(this.timer);
        this.asking?.abort();
        this.asking = null;
      }
      ask() {
        const state = this.view.state;
        const main = state.selection.main;
        if (!source.enabled() || state.selection.ranges.length !== 1 || !main.empty) return;
        if (completionStatus(state) !== null || state.readOnly) return;
        const asking = new AbortController();
        this.asking = asking;
        const doc = state.doc;
        const pos = main.head;
        void (async () => {
          const version = await source.settled();
          if (version === null || asking.signal.aborted) return;
          const text = await source.ask(version, pos, asking.signal);
          const now = this.view.state;
          // The text or the cursor moved on: this suggestion is for a place that is gone.
          if (asking.signal.aborted || !text || now.doc !== doc || now.selection.main.head !== pos) return;
          if (completionStatus(now) !== null) return;
          this.view.dispatch({ effects: setGhost.of({ pos, text }) });
        })().catch((reason: unknown) => {
          if (!asking.signal.aborted) onError(reason);
        });
      }
      destroy() {
        this.stop();
      }
    },
  );
  return [
    ghostField,
    asker,
    // Before Tab's indenting and templates, and Escape's other uses; each passes when nothing
    // is suggested.
    Prec.highest(
      keymap.of([
        { key: "Tab", run: acceptInlineSuggestion },
        { key: "Mod-ArrowRight", run: acceptInlineWord },
        { key: "Escape", run: rejectInlineSuggestion },
      ]),
    ),
  ];
}
