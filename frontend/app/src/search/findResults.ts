// Find in files results as the dialog shows them: one row per file, then one per matched line.

export interface LineMatch {
  /** Zero-based. */
  line: number;
  preview: string;
  /** Where the preview starts in the line (UTF-16). */
  previewStart: number;
  /** `[start, end)` in the line (UTF-16). */
  ranges: [number, number][];
}

export interface FileMatches {
  path: string;
  relative: string;
  lines: LineMatch[];
}

export interface Summary {
  files: number;
  matches: number;
  searched: number;
  limited: boolean;
  cancelled: boolean;
}

export type Row =
  | { kind: "file"; file: FileMatches }
  | { kind: "line"; file: FileMatches; match: LineMatch };

export function rows(files: FileMatches[]): Row[] {
  return files.flatMap((file) => [
    { kind: "file" as const, file },
    ...file.lines.map((match) => ({ kind: "line" as const, file, match })),
  ]);
}

/** The preview cut into runs, the matched ones marked; ranges outside the preview are dropped. */
export function segments(match: LineMatch): { text: string; marked: boolean }[] {
  const { preview, previewStart } = match;
  const parts: { text: string; marked: boolean }[] = [];
  let at = 0;
  for (const [start, end] of match.ranges) {
    const from = Math.max(start - previewStart, at);
    const to = Math.min(end - previewStart, preview.length);
    if (to <= from) continue;
    if (from > at) parts.push({ text: preview.slice(at, from), marked: false });
    parts.push({ text: preview.slice(from, to), marked: true });
    at = to;
  }
  if (at < preview.length) parts.push({ text: preview.slice(at), marked: false });
  return parts;
}

/** The file name and the folder it is in. */
export function splitPath(relative: string): { name: string; folder: string } {
  const slash = relative.lastIndexOf("/");
  return slash < 0 ? { name: relative, folder: "" } : { name: relative.slice(slash + 1), folder: relative.slice(0, slash) };
}
