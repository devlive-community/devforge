// The rows of the lists of places to go back to: the files shown lately and the bookmarks.

import type { Bookmark } from "@devforge/editor";

export interface RecentFile {
  path: string;
  name: string;
  folder: string;
  openedAt: number;
  editedAt: number | null;
}

export interface BookmarkedFile {
  path: string;
  name: string;
  folder: string;
  exists: boolean;
  items: Bookmark[];
}

export interface VisitedRow {
  key: string;
  path: string;
  name: string;
  folder: string;
  /** The bookmarked line, counted from 1, and its text; not for files. */
  line?: number;
  text?: string;
  exists: boolean;
}

/** Whether every word of `query` is in one of `texts`, ignoring case. */
function matches(query: string, texts: string[]): boolean {
  const all = texts.join("\n").toLowerCase();
  return query.toLowerCase().split(/\s+/).every((word) => all.includes(word));
}

/** The files shown lately, or those edited lately only, the last one first. */
export function recentRows(files: RecentFile[], edited: boolean, query: string): VisitedRow[] {
  const wanted = edited ? files.filter((file) => file.editedAt !== null).sort((a, b) => (b.editedAt ?? 0) - (a.editedAt ?? 0)) : files;
  return wanted
    .filter((file) => matches(query, [file.name, file.folder]))
    .map(({ path, name, folder }) => ({ key: path, path, name, folder, exists: true }));
}

export function bookmarkRows(files: BookmarkedFile[], query: string): VisitedRow[] {
  return files.flatMap(({ path, name, folder, exists, items }) =>
    items
      .filter(({ text }) => matches(query, [name, folder, text]))
      .map(({ line, text }) => ({ key: `${path}:${line}`, path, name, folder, line, text, exists })),
  );
}

/** The row to start on: the file before the one shown now, which a second Enter goes back to. */
export function firstRow(rows: VisitedRow[], shown: string | undefined): number {
  return rows.length > 1 && rows[0]?.line === undefined && rows[0]?.path === shown ? 1 : 0;
}
