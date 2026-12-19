// The lines of a document changed since its base (the file as version control has it, say):
// which were added, changed or taken away, what each change put in place of the base's lines,
// and the texts that put one change back or take it into the base.

import { diffLines, splitLines } from "./merge3.ts";

/** How a stretch of lines differs from the base. */
export type ChangeKind = "added" | "modified" | "deleted";

/** One change: document lines `from` up to `to` (from 0) took the place of base lines
 * `baseFrom` up to `baseTo`. A deletion has no document lines (`from === to`). */
export interface LineChange {
  kind: ChangeKind;
  from: number;
  to: number;
  baseFrom: number;
  baseTo: number;
}

/** A line without its line break, so texts with other line breaks compare alike. */
function bare(line: string): string {
  return line.endsWith("\r\n") ? line.slice(0, -2) : line.endsWith("\n") ? line.slice(0, -1) : line;
}

/** The changes making `base` into `text`, in order. */
export function lineChanges(base: string, text: string): LineChange[] {
  const a = splitLines(base).map(bare);
  const b = splitLines(text).map(bare);
  return diffLines(a, b).map(({ a: was, b: now }) => ({
    kind: was.from === was.to ? "added" : now.from === now.to ? "deleted" : "modified",
    from: now.from,
    to: now.to,
    baseFrom: was.from,
    baseTo: was.to,
  }));
}

/** The base's lines a change replaced, without their line breaks. */
export function baseLines(base: string, change: LineChange): string[] {
  return splitLines(base).slice(change.baseFrom, change.baseTo).map(bare);
}

/** One edit of a text: characters `from` up to `to` become `insert`. */
export interface TextEdit {
  from: number;
  to: number;
  insert: string;
}

/** Where line `n` (from 0) of `lines` starts in their text. */
function offsetOf(lines: readonly string[], n: number): number {
  let offset = 0;
  for (let i = 0; i < n && i < lines.length; i++) offset += lines[i]!.length;
  return offset;
}

/** The line break `text` uses, `\n` when it has none. */
function breakOf(text: string): string {
  const at = text.indexOf("\n");
  return at > 0 && text[at - 1] === "\r" ? "\r\n" : "\n";
}

/**
 * Replaces `lines[from, to)` with `put` (lines with their breaks) and joins them, keeping the
 * text's last line break or its lack of one.
 */
function spliced(lines: readonly string[], from: number, to: number, put: readonly string[], eol: string): string {
  const out = [...lines.slice(0, from), ...put, ...lines.slice(to)];
  // A line that was last and lost its break, now followed by others, needs one.
  for (let i = 0; i < out.length - 1; i++) if (!out[i]!.endsWith("\n")) out[i] = out[i]! + eol;
  return out.join("");
}

/** The edit of `text` putting `change` back as the base had it. */
export function rollback(base: string, text: string, change: LineChange): TextEdit {
  const docLines = splitLines(text);
  const eol = breakOf(text);
  const put = splitLines(base)
    .slice(change.baseFrom, change.baseTo)
    .map((line) => bare(line) + eol);
  const from = offsetOf(docLines, change.from);
  const to = offsetOf(docLines, change.to);
  const atEnd = change.to >= docLines.length;
  const lastHasBreak = text.endsWith("\n");
  let insert = put.join("");
  if (atEnd && !lastHasBreak && insert.endsWith(eol)) {
    // The text's last line had no break: what replaces it at the end has none either, and a
    // line put after that last line starts on a line of its own.
    insert = insert.slice(0, -eol.length);
    if (change.from === change.to && from === text.length && text.length > 0) insert = eol + insert;
  }
  return { from, to, insert };
}

/** The base with `change` taken into it (the file as staging that change leaves it). */
export function staged(base: string, text: string, change: LineChange): string {
  const eol = breakOf(base);
  const put = splitLines(text)
    .slice(change.from, change.to)
    .map((line) => bare(line) + (line.endsWith("\n") ? eol : ""));
  return spliced(splitLines(base), change.baseFrom, change.baseTo, put, eol);
}

/** The changes touching document lines `first` to `last` (from 0, both included); a deletion
 * touches the line it sits before and the one above it. */
export function changesIn(changes: readonly LineChange[], first: number, last: number): LineChange[] {
  return changes.filter((change) =>
    change.from === change.to ? change.from >= first && change.from <= last + 1 : change.from <= last && change.to > first,
  );
}
