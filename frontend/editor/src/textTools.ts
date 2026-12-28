// What the window's commands do to the text of the selected lines or names: sort them, take out
// the ones that are there twice, join them, and write a name in another case.

import { EditorSelection, type ChangeSpec, type EditorState } from "@codemirror/state";
import type { EditorView } from "@codemirror/view";

/** The lines `state`'s selections touch, those next to each other together; all lines when nothing is selected. */
function blocks(state: EditorState): { from: number; to: number }[] {
  const { doc, selection } = state;
  if (selection.ranges.every((range) => range.empty)) {
    // An empty last line is the end of the line before.
    const last = doc.line(doc.lines);
    return [{ from: 0, to: last.length === 0 && doc.lines > 1 ? last.from - 1 : doc.length }];
  }
  const out: { from: number; to: number }[] = [];
  for (const range of selection.ranges) {
    const from = doc.lineAt(range.from).from;
    const end = doc.lineAt(range.to);
    // Selected up to the start of a line, that line is not one of them.
    const to = !range.empty && end.from === range.to && end.from > from ? end.from - 1 : end.to;
    const before = out.at(-1);
    if (before && from <= before.to + 1) before.to = Math.max(before.to, to);
    else out.push({ from, to });
  }
  return out;
}

function changeLines(view: EditorView, change: (lines: string[]) => string[]): boolean {
  const { state } = view;
  if (state.readOnly) return false;
  const changes: ChangeSpec[] = [];
  const kept: { from: number; to: number }[] = [];
  for (const { from, to } of blocks(state)) {
    const lines = state.doc.slice(from, to).toString().split("\n");
    const next = change(lines);
    kept.push({ from, to });
    if (next.length !== lines.length || next.some((line, i) => line !== lines[i])) {
      changes.push({ from, to, insert: state.toText(next.join("\n")) });
    }
  }
  if (changes.length === 0) return true;
  const set = state.changes(changes);
  const whole = state.selection.ranges.every((range) => range.empty);
  view.dispatch({
    changes: set,
    ...(whole ? {} : { selection: EditorSelection.create(kept.map(({ from, to }) => EditorSelection.range(set.mapPos(from, -1), set.mapPos(to, 1)))) }),
    scrollIntoView: true,
    userEvent: "input",
  });
  return true;
}

const compare = (a: string, b: string) => {
  const [x, y] = [a.toLowerCase(), b.toLowerCase()];
  return x < y ? -1 : x > y ? 1 : a < b ? -1 : a > b ? 1 : 0;
};

/** The lines from A to Z, whatever their case; those that are already, from Z to A. */
export function sorted(lines: readonly string[]): string[] {
  const up = [...lines].sort(compare);
  return up.every((line, i) => line === lines[i]) ? up.reverse() : up;
}

/** The lines without those that were there before; empty lines all stay. */
export function unique(lines: readonly string[]): string[] {
  const seen = new Set<string>();
  return lines.filter((line) => line.trim() === "" || (!seen.has(line) && seen.add(line)));
}

export const sortLines = (view: EditorView): boolean => changeLines(view, sorted);
export const uniqueLines = (view: EditorView): boolean => changeLines(view, unique);

/** Puts the selected lines in one, or the line of the cursor and the next. */
export function joinLines(view: EditorView): boolean {
  const { state } = view;
  if (state.readOnly) return false;
  const { doc } = state;
  const changes: { from: number; to: number; insert: string }[] = [];
  let joined = -1;
  for (const range of state.selection.ranges) {
    const first = doc.lineAt(range.from).number;
    const end = doc.lineAt(range.to);
    const last = Math.max(first + 1, end.from === range.to && end.number > first + 1 ? end.number - 1 : end.number);
    for (let n = Math.max(first, joined); n < last && n < doc.lines; n++) {
      const [line, next] = [doc.line(n), doc.line(n + 1)];
      const from = line.from + line.text.trimEnd().length;
      let start = next.text.length - next.text.trimStart().length;
      // A comment that goes on in the next line loses the sign it starts with there.
      const sign = state.languageDataAt<{ line?: string }>("commentTokens", line.from)[0]?.line;
      if (sign && line.text.includes(sign) && next.text.startsWith(sign, start)) {
        start += sign.length;
        start += next.text.length - start - next.text.slice(start).trimStart().length;
      }
      const empty = line.text.trim() === "" || start === next.text.length;
      // A line that is empty has no indentation to keep.
      changes.push({ from: line.text.trim() === "" ? line.from : from, to: next.from + (line.text.trim() === "" ? 0 : start), insert: empty ? "" : " " });
      joined = n + 1;
    }
  }
  if (changes.length === 0) return false;
  view.dispatch({ changes, scrollIntoView: true, userEvent: "input" });
  return true;
}

/** Writes each selection, or the word at each cursor, as `write` has it; it is selected then. */
function rewrite(view: EditorView, write: (text: string) => string): boolean {
  const { state } = view;
  if (state.readOnly) return false;
  let any = false;
  const spec = state.changeByRange((range) => {
    const at = range.empty ? (state.wordAt(range.head) ?? range) : range;
    const text = state.sliceDoc(at.from, at.to);
    const next = write(text);
    if (next === text) return { range };
    any = true;
    const insert = state.toText(next);
    return { changes: { from: at.from, to: at.to, insert }, range: EditorSelection.range(at.from, at.from + insert.length) };
  });
  if (any) view.dispatch(state.update(spec, { scrollIntoView: true, userEvent: "input" }));
  return any;
}

/** In capitals, or in small letters when it is in capitals already. */
export const otherCase = (text: string): string => (text === text.toUpperCase() ? text.toLowerCase() : text.toUpperCase());

export const toggleCase = (view: EditorView): boolean => rewrite(view, otherCase);

const capital = (word: string) => word.charAt(0).toUpperCase() + word.slice(1);

/** The words of a name: `parseHTMLText2`, `parse_html_text2`, `parse-html-text2`. */
export function words(name: string): string[] {
  return name
    .replace(/(\p{Ll}|\d)(\p{Lu})/gu, "$1 $2")
    .replace(/(\p{Lu})(\p{Lu}\p{Ll})/gu, "$1 $2")
    .split(/[\s_-]+/)
    .filter((word) => word !== "")
    .map((word) => word.toLowerCase());
}

const STYLES: ((words: string[]) => string)[] = [
  (all) => all.map((word, i) => (i === 0 ? word : capital(word))).join(""),
  (all) => all.map(capital).join(""),
  (all) => all.join("_"),
  (all) => all.join("_").toUpperCase(),
  (all) => all.join("-"),
];

/** `name` in the naming style after its own: camelCase, PascalCase, snake_case, SCREAMING_SNAKE_CASE, kebab-case. */
export function nextStyle(name: string): string {
  if (!/^[\p{L}\p{N}_-]+$/u.test(name)) return name;
  const all = words(name);
  if (all.length === 0) return name;
  // Signs before and after, as in `_private`, stay.
  const before = /^[_-]*/.exec(name)?.[0] ?? "";
  const after = /[_-]*$/.exec(name)?.[0] ?? "";
  const bare = name.slice(before.length, name.length - after.length);
  // One word looks the same in some of them.
  const written = [...new Set(STYLES.map((style) => style(all)))];
  const now = written.indexOf(bare);
  for (let i = 1; i <= written.length; i++) {
    const next = written[(now + i + written.length) % written.length];
    if (next !== undefined && next !== bare) return before + next + after;
  }
  return name;
}

export const switchNaming = (view: EditorView): boolean => rewrite(view, nextStyle);
