// A note after the text of the line the cursor is on, such as who last changed the line, when
// and why. The notes of the whole file are asked for once and again when told they may be out
// of date; until then they move with their lines, and a line that was edited loses its note.

import { type EditorState, type Extension, RangeSet, RangeValue, StateEffect, StateField } from "@codemirror/state";
import { Decoration, type DecorationSet, EditorView, ViewPlugin, type ViewUpdate, WidgetType } from "@codemirror/view";

import type { AnnotationLine } from "./annotations.ts";
import { outdated } from "./outdated.ts";

/** What the notes need of the document. */
export interface LineNoteSource {
  /** The notes of the text as the core has it; `null` when there are none. */
  ask(): Promise<AnnotationLine[] | null>;
  /** The version once what was typed reached the core. */
  settled(): Promise<number | null>;
  /** The version the editor's text is at. */
  version(): number;
}

/** Asks for the notes again: a commit was made, say. */
export const refreshLineNotes = StateEffect.define<null>();

export const setLineNotes = StateEffect.define<AnnotationLine[]>();

class Note extends RangeValue {
  readonly text: string;
  readonly tooltip: string | null;
  constructor(text: string, tooltip: string | null) {
    super();
    this.text = text;
    this.tooltip = tooltip;
  }
  override eq(other: RangeValue): boolean {
    return other instanceof Note && other.text === this.text && other.tooltip === this.tooltip;
  }
}

/** The notes of `lines` at the beginnings of their lines. */
function placed(state: EditorState, lines: readonly AnnotationLine[]): RangeSet<Note> {
  const ranges = lines
    .filter((note) => note.inline && note.line >= 1 && note.line <= state.doc.lines)
    .map((note) => new Note(note.inline as string, note.tooltip ?? null).range(state.doc.line(note.line).from));
  return RangeSet.of(ranges, true);
}

const notes = StateField.define<RangeSet<Note>>({
  create: () => RangeSet.empty,
  update(value, tr) {
    let next = value;
    if (tr.docChanged) {
      const { startState } = tr;
      const edited: [number, number][] = [];
      tr.changes.iterChangedRanges((from, to) =>
        edited.push([startState.doc.lineAt(from).from, startState.doc.lineAt(to).from]),
      );
      next = value
        .update({ filter: (at) => !edited.some(([from, to]) => from <= at && at <= to) })
        .map(tr.changes);
    }
    for (const effect of tr.effects) if (effect.is(setLineNotes)) next = placed(tr.state, effect.value);
    return next;
  },
});

/** The note of the line that begins at `from`. */
export function lineNote(state: EditorState, from: number): { text: string; tooltip: string | null } | null {
  let found: Note | null = null;
  state.field(notes, false)?.between(from, from, (_from, _to, note) => {
    found = note;
    return false;
  });
  return found;
}

class NoteWidget extends WidgetType {
  readonly text: string;
  readonly tooltip: string | null;
  constructor(text: string, tooltip: string | null) {
    super();
    this.text = text;
    this.tooltip = tooltip;
  }
  override eq(other: NoteWidget): boolean {
    return other.text === this.text && other.tooltip === this.tooltip;
  }
  toDOM(): HTMLElement {
    const dom = document.createElement("span");
    dom.className = "cm-df-line-note";
    dom.textContent = this.text;
    if (this.tooltip) dom.title = this.tooltip;
    return dom;
  }
  override ignoreEvent(): boolean {
    return false;
  }
}

const shown = EditorView.decorations.compute([notes, "selection", "doc"], (state): DecorationSet => {
  const { main, ranges } = state.selection;
  if (ranges.length > 1 || !main.empty) return Decoration.none;
  const line = state.doc.lineAt(main.head);
  const note = lineNote(state, line.from);
  if (!note) return Decoration.none;
  return Decoration.set(Decoration.widget({ widget: new NoteWidget(note.text, note.tooltip), side: 100 }).range(line.to));
});

/** How long after they may be out of date the notes are asked for. */
const PAUSE_MS = 700;

export function lineNotes(source: LineNoteSource, onError: (reason: unknown) => void): Extension {
  return [
    notes,
    shown,
    EditorView.theme({
      ".cm-df-line-note": {
        fontFamily: "var(--font-sans)",
        fontSize: "0.9em",
        color: "var(--df-fg-subtle)",
        marginLeft: "3em",
        whiteSpace: "pre",
        userSelect: "none",
      },
    }),
    ViewPlugin.fromClass(
      class {
        timer: ReturnType<typeof setTimeout> | undefined;
        asking = false;
        stale = false;
        gone = false;
        readonly view: EditorView;
        constructor(view: EditorView) {
          this.view = view;
          this.schedule();
        }
        update(update: ViewUpdate) {
          if (update.transactions.some((tr) => tr.effects.some((e) => e.is(refreshLineNotes)))) this.schedule();
        }
        schedule() {
          clearTimeout(this.timer);
          this.timer = setTimeout(() => void this.ask(), PAUSE_MS);
        }
        async ask() {
          // One at a time: a long file's take a while.
          if (this.asking) {
            this.stale = true;
            return;
          }
          this.asking = true;
          this.stale = false;
          try {
            const version = await source.settled();
            const lines = version === null ? null : await source.ask();
            if (this.gone || version === null) return;
            if (source.version() === version) this.view.dispatch({ effects: setLineNotes.of(lines ?? []) });
            else this.stale = true;
          } catch (reason) {
            if (outdated(reason)) this.stale = true;
            else if (!this.gone) onError(reason);
          } finally {
            this.asking = false;
            if (this.stale && !this.gone) this.schedule();
          }
        }
        destroy() {
          this.gone = true;
          clearTimeout(this.timer);
        }
      },
    ),
  ];
}
