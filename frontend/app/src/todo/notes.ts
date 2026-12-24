// The notes left in the code (TODO, FIXME) as their window lists them.

import type { FileMatches } from "../search/findResults.ts";

export interface Note {
  path: string;
  /** Zero-based, as the places in the line (UTF-16). */
  line: number;
  from: number;
  to: number;
  word: string;
  /** What follows the word. */
  text: string;
}

export interface NoteFile {
  path: string;
  relative: string;
  notes: Note[];
}

/** The regular expression finding `words`, each whole; null when there are none. */
export function pattern(words: unknown): string | null {
  if (!Array.isArray(words)) return null;
  const parts = words
    .filter((word): word is string => typeof word === "string" && word.trim() !== "")
    .map((word) => word.trim())
    // A boundary only beside a letter: `@todo` and words of other scripts have none.
    .map((word) => `${/^\w/.test(word) ? "\\b" : ""}${word.replace(/[\\^$.*+?()[\]{}|#&~-]/g, "\\$&")}${/\w$/.test(word) ? "\\b" : ""}`);
  return parts.length > 0 ? parts.join("|") : null;
}

/** The notes of `files` by path, one per line, narrowed to those holding `query`. */
export function noteFiles(files: readonly FileMatches[], query: string): NoteFile[] {
  const wanted = query.trim().toLowerCase();
  return files
    .map(({ path, relative, lines }) => {
      const whole = relative.toLowerCase().includes(wanted);
      const notes = lines.flatMap((match): Note[] => {
        const range = match.ranges[0];
        if (!range) return [];
        const [from, to] = range;
        const word = match.preview.slice(from - match.previewStart, to - match.previewStart);
        const text = match.preview
          .slice(to - match.previewStart)
          .replace(/\s*(\*\/|-->)\s*$/, "")
          .replace(/^[\s:]+/, "")
          .trimEnd();
        return whole || `${word} ${text}`.toLowerCase().includes(wanted) ? [{ path, line: match.line, from, to, word, text }] : [];
      });
      return { path, relative, notes };
    })
    .filter((file) => file.notes.length > 0)
    .sort((a, b) => (a.relative < b.relative ? -1 : 1));
}
