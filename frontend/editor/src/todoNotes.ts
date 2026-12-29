// The notes left in the code (TODO, FIXME): their words stand out in the text, and the strip
// beside it shows where they are.

import { type EditorState, type Extension, Facet, RangeSetBuilder, StateField } from "@codemirror/state";
import { Decoration, type DecorationSet, EditorView } from "@codemirror/view";

/** Longer texts are not looked through again after each change. */
const MAX_TEXT = 1_000_000;
/** The most notes marked in one file. */
const MOST = 2000;

export interface TodoNote {
  from: number;
  to: number;
}

/** Where `pattern` (a regular expression) finds a note in `text`. */
export function notesOf(text: string, pattern: string): TodoNote[] {
  const found: TodoNote[] = [];
  if (pattern === "" || text.length > MAX_TEXT) return found;
  for (const match of text.matchAll(new RegExp(pattern, "g"))) {
    if (match[0] !== "") found.push({ from: match.index, to: match.index + match[0].length });
    if (found.length === MOST) break;
  }
  return found;
}

const words = Facet.define<string, string>({ combine: (values) => values[0] ?? "" });

const notes = StateField.define<TodoNote[]>({
  create: (state) => notesOf(state.doc.toString(), state.facet(words)),
  update: (value, { docChanged, startState, state }) => (docChanged || startState.facet(words) !== state.facet(words) ? notesOf(state.doc.toString(), state.facet(words)) : value),
  provide: (field) => EditorView.decorations.from(field, drawn),
});

const mark = Decoration.mark({ class: "cm-df-todo" });

function drawn(found: readonly TodoNote[]): DecorationSet {
  const builder = new RangeSetBuilder<Decoration>();
  for (const { from, to } of found) builder.add(from, to, mark);
  return builder.finish();
}

const NONE: TodoNote[] = [];

/** The notes of `state`; the same list as long as they are. */
export function todoNotesOf(state: EditorState): readonly TodoNote[] {
  return state.field(notes, false) ?? NONE;
}

/** Marks what `pattern` finds; nothing when it is empty. */
export function todoNotes(pattern: string): Extension {
  if (pattern === "") return [];
  return [
    words.of(pattern),
    notes,
    EditorView.baseTheme({
      ".cm-df-todo, .cm-df-todo span": { color: "var(--df-warning)", fontWeight: "600" },
    }),
  ];
}
