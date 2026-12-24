// Places and web addresses in a program's output, kept pure so it can be tested without a page.
// How places are written comes from plugins (crates/app/devforge-desktop/src/console_filters.rs).

import type { Piece, Style } from "./ansi.ts";

/** A file as the output names it: a path, or a name with the package it is in. */
export interface Place {
  file: string;
  package: string | null;
  /** A mere name: only the file right there is meant, not one of that name anywhere. */
  near?: boolean;
}

export type Target =
  | { kind: "url"; url: string }
  /** `line` and `column` from 1. */
  | { kind: "place"; place: Place; line: number; column: number; problem?: Complaint };

/** What a compiler says is wrong at a place. */
export interface Complaint {
  severity: "error" | "warning";
  message: string;
}

export interface Link {
  start: number;
  end: number;
  target: Target;
}

/** Longer lines (minified code, data) are not looked through. */
const LONGEST_LINE = 2_000;
const URL = /https?:\/\/[^\s<>"'`\x00-\x1f]+/g;

/**
 * Paths as programs and people write them, with or without a line: `src/a.txt`, `./a.txt:3:5`,
 * `a.txt(3,5)`, `C:\\p\\a.txt`. For the terminal, where any program writes.
 */
const PATH =
  /(?<![\p{L}\p{N}_./\\~@%+-])(?<file>(?:[A-Za-z]:[\\/]|\.{0,2}\/)?[\p{L}\p{N}_.@%+~-]+(?:[\\/][\p{L}\p{N}_.@%+~-]+)*)(?::(?<line>\d+)(?::(?<column>\d+))?|\((?<line2>\d+)(?:,(?<column2>\d+))?\))?/gu;

/** The paths of a line that stand apart from `links`, for the core to tell which are files. */
export function pathsOfLine(line: string, links: readonly Link[]): Link[] {
  if (line.length > LONGEST_LINE) return [];
  const paths: Link[] = [];
  for (const match of line.matchAll(PATH)) {
    const groups = match.groups ?? {};
    const at = groups.line ?? groups.line2;
    let file = groups.file ?? "";
    let text = match[0];
    // The end of a sentence is not part of a name.
    if (at === undefined) {
      file = file.replace(/\.+$/, "");
      text = file;
    }
    const folders = /[\\/]/.test(file);
    if (!folders && !/\.\p{L}/u.test(file) && at === undefined && !/^\p{Lu}[\p{L}]+$/u.test(file)) continue;
    const [start, end] = [match.index, match.index + text.length];
    if (links.some((link) => link.start < end && start < link.end)) continue;
    paths.push({
      start,
      end,
      target: {
        kind: "place",
        place: { file, package: null, ...(folders ? {} : { near: true }) },
        line: number(at),
        column: number(groups.column ?? groups.column2),
      },
    });
  }
  return paths;
}

/** The patterns as this page's regular expressions; one it cannot read is left out. */
export function compile(patterns: readonly string[]): RegExp[] {
  return patterns.flatMap((pattern) => {
    try {
      return [new RegExp(pattern, "g")];
    } catch {
      return [];
    }
  });
}

/** `url` without what more likely belongs to the sentence around it. */
function trimUrl(url: string): string {
  let end = url.length;
  for (; end > 0; end--) {
    const last = url[end - 1] ?? "";
    if (".,;:!?".includes(last)) continue;
    const open = last === ")" ? "(" : last === "]" ? "[" : null;
    if (!open) break;
    const kept = url.slice(0, end);
    if (kept.split(open).length >= kept.split(last).length) break;
  }
  return url.slice(0, end);
}

const number = (text: string | undefined) => Math.max(Number.parseInt(text ?? "1", 10) || 1, 1);

/** The links of one line, in order; of two that overlap, the one found first. */
export function linksOfLine(line: string, filters: readonly RegExp[]): Link[] {
  if (line.length > LONGEST_LINE) return [];
  const links: Link[] = [];
  const add = (link: Link) => {
    if (link.end > link.start && !links.some((l) => l.start < link.end && link.start < l.end)) links.push(link);
  };
  if (line.includes("://")) {
    for (const match of line.matchAll(URL)) {
      const url = trimUrl(match[0]);
      add({ start: match.index, end: match.index + url.length, target: { kind: "url", url } });
    }
  }
  for (const filter of filters) {
    for (const match of line.matchAll(filter)) {
      const file = match.groups?.file;
      if (!file) continue;
      const text = match.groups?.link ?? match[0];
      const message = match.groups?.message;
      const start = match.index + match[0].indexOf(text);
      add({
        start,
        end: start + text.length,
        target: {
          kind: "place",
          place: { file, package: match.groups?.package ?? null },
          line: number(match.groups?.line),
          column: number(match.groups?.column),
          ...(message ? { problem: { severity: match.groups?.warning ? ("warning" as const) : ("error" as const), message } } : {}),
        },
      });
    }
  }
  return links.sort((a, b) => a.start - b.start);
}

function linksOfLines(text: string, at: number, filters: readonly RegExp[]): Link[] {
  const links: Link[] = [];
  for (let start = 0; start < text.length; ) {
    const newline = text.indexOf("\n", start);
    const end = newline < 0 ? text.length : newline;
    for (const link of linksOfLine(text.slice(start, end), filters)) {
      links.push({ ...link, start: link.start + at + start, end: link.end + at + start });
    }
    start = end + 1;
  }
  return links;
}

/**
 * Finds the links of blocks of output. What a piece says between its first and last line ends
 * stands on its own and is looked through once: only the lines pieces share are read again as a
 * block grows.
 */
export function finder(filters: readonly RegExp[]): (pieces: readonly Piece[]) => Link[] {
  const inner = new WeakMap<Piece, Link[]>();
  return (pieces) => {
    const links: Link[] = [];
    let at = 0;
    /** The line the pieces so far leave unfinished, and where it starts. */
    let open = "";
    let openAt = 0;
    for (const piece of pieces) {
      const first = piece.text.indexOf("\n");
      if (first < 0) {
        open += piece.text;
      } else {
        links.push(...linksOfLines(open + piece.text.slice(0, first), openAt, filters));
        const last = piece.text.lastIndexOf("\n");
        let own = inner.get(piece);
        if (!own) {
          own = first < last ? linksOfLines(piece.text.slice(first + 1, last), first + 1, filters) : [];
          inner.set(piece, own);
        }
        for (const link of own) links.push({ ...link, start: link.start + at, end: link.end + at });
        open = piece.text.slice(last + 1);
        openAt = at + last + 1;
      }
      at += piece.text.length;
    }
    links.push(...linksOfLines(open, openAt, filters));
    return links;
  };
}

/** Text of one style, linked or not. */
export interface Part {
  text: string;
  style: Style;
  target: Target | null;
}

/** `pieces` cut where `links` (in order) start and end. */
export function cut(pieces: readonly Piece[], links: readonly Link[]): Part[] {
  const parts: Part[] = [];
  let at = 0;
  let next = 0;
  for (const { text, style } of pieces) {
    const end = at + text.length;
    let from = at;
    while (from < end) {
      while (next < links.length && (links[next]?.end ?? 0) <= from) next++;
      const link = links[next];
      const inside = link !== undefined && link.start <= from;
      const to = Math.min(end, link === undefined ? end : inside ? link.end : link.start);
      parts.push({ text: text.slice(from - at, to - at), style, target: inside ? link.target : null });
      from = to;
    }
    at = end;
  }
  return parts;
}

/** What tells one place from another. */
export const keyOf = (place: Place) => `${place.package ?? ""}\n${place.file}`;
