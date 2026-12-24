// Bookmarked lines: their numbers are marked, and the marks move with the code.
//
// The page owns the bookmarks (the core keeps them): it sets a file's with `setBookmarks` and
// hears through `onChange` when the user toggles one or edits move or change them. Lines are
// 1-based. A bookmark carries its line's text, so that it is found again when the file was
// changed somewhere else.

import { type EditorState, type Extension, RangeSet, RangeSetBuilder, StateEffect, StateField, type Text } from "@codemirror/state";
import { EditorView, GutterMarker, lineNumberMarkers } from "@codemirror/view";

export interface Bookmark {
  line: number;
  /** The line's text without the space around it. */
  text: string;
}

/** How far from its line a bookmark is looked for. */
const REACH = 500;

class BookmarkMarker extends GutterMarker {
  // Pushed down with the code by edits right at the start of its line.
  override startSide = 1;
  override endSide = 1;
  override elementClass = "cm-df-bookmark";

  override eq(other: GutterMarker): boolean {
    return other instanceof BookmarkMarker;
  }
}

const marker = new BookmarkMarker();

/** Replaces the file's bookmarks. */
export const setBookmarks = StateEffect.define<readonly Bookmark[]>();
/** Toggles the bookmark of a line (1-based). */
const toggleLine = StateEffect.define<number>();

/** The line of `doc` that `bookmark` is on: its own, or the nearest with the same text. */
export function placeOf(doc: Text, bookmark: Bookmark): number | null {
  const is = (line: number) => line >= 1 && line <= doc.lines && doc.line(line).text.trim().slice(0, bookmark.text.length || undefined) === bookmark.text;
  if (is(bookmark.line)) return bookmark.line;
  if (bookmark.text) {
    for (let away = 1; away <= REACH; away += 1) {
      if (is(bookmark.line - away)) return bookmark.line - away;
      if (is(bookmark.line + away)) return bookmark.line + away;
    }
  }
  return bookmark.line >= 1 && bookmark.line <= doc.lines ? bookmark.line : null;
}

function build(doc: Text, lines: readonly number[]): RangeSet<GutterMarker> {
  const builder = new RangeSetBuilder<GutterMarker>();
  for (const line of [...new Set(lines)].sort((a, b) => a - b)) {
    const { from } = doc.line(line);
    builder.add(from, from, marker);
  }
  return builder.finish();
}

function linesOf(set: RangeSet<GutterMarker>, doc: Text): number[] {
  const lines: number[] = [];
  for (const cursor = set.iter(); cursor.value; cursor.next()) {
    const line = doc.lineAt(cursor.from).number;
    if (lines.at(-1) !== line) lines.push(line);
  }
  return lines;
}

const field = StateField.define<RangeSet<GutterMarker>>({
  create: () => RangeSet.empty,
  update(set, transaction) {
    let next = set.map(transaction.changes);
    const doc = transaction.newDoc;
    for (const effect of transaction.effects) {
      if (effect.is(setBookmarks)) {
        next = build(doc, effect.value.map((bookmark) => placeOf(doc, bookmark)).filter((line) => line !== null));
      } else if (effect.is(toggleLine)) {
        const lines = linesOf(next, doc);
        next = build(doc, lines.includes(effect.value) ? lines.filter((line) => line !== effect.value) : [...lines, effect.value]);
      }
    }
    return next;
  },
  provide: (own) => lineNumberMarkers.from(own),
});

/** The bookmarks of `state`, on the lines they are on now. */
export function currentBookmarks(state: EditorState): Bookmark[] {
  const set = state.field(field, false);
  return set ? linesOf(set, state.doc).map((line) => ({ line, text: state.doc.line(line).text.trim() })) : [];
}

/** Whether two lists are the same bookmarks. */
export function sameBookmarks(a: readonly Bookmark[], b: readonly Bookmark[]): boolean {
  return a.length === b.length && a.every((one, i) => one.line === b[i]?.line && one.text === b[i]?.text);
}

/** Toggles the bookmark on the line of the main cursor. */
export function toggleBookmark(view: EditorView): boolean {
  if (!view.state.field(field, false)) return false;
  view.dispatch({ effects: toggleLine.of(view.state.doc.lineAt(view.state.selection.main.head).number) });
  return true;
}

/** Marks bookmarked lines; `onChange` hears the file's bookmarks when the user changed them. */
export function bookmarks(onChange: (bookmarks: Bookmark[]) => void): Extension {
  return [
    field,
    EditorView.updateListener.of((update) => {
      const set = update.transactions.some((t) => t.effects.some((e) => e.is(setBookmarks)));
      if (set || (!update.docChanged && !update.transactions.some((t) => t.effects.some((e) => e.is(toggleLine))))) return;
      const after = currentBookmarks(update.state);
      if (!sameBookmarks(currentBookmarks(update.startState), after)) onChange(after);
    }),
  ];
}
