// Where find in files looks: the whole project, or the files and folders the page knows of.

import type { DecorationIndex, DecorationKind } from "../files/decorationIndex.ts";

export type FindScope = "project" | "open" | "changed" | "folder";
export const SCOPES: readonly FindScope[] = ["project", "open", "changed", "folder"];

/** The marks of files whose text is not committed; a deleted one has none. */
const UNCOMMITTED = new Set<DecorationKind>(["added", "modified", "renamed", "untracked", "conflict"]);

/** The files with changes that are not committed, and folders that are new as a whole. */
export function uncommitted(index: DecorationIndex): string[] {
  const files = [...index.exact].filter(([, mark]) => UNCOMMITTED.has(mark.kind)).map(([path]) => path);
  const folders = index.folders.filter(({ decoration }) => UNCOMMITTED.has(decoration.kind)).map(({ path }) => path);
  return [...files, ...folders].sort();
}

/** What of `scope` the core is asked for: `directory`, or `paths`; null while no folder is chosen. */
export function scopeQuery(
  scope: FindScope,
  { folder, open, index }: { folder: string; open: readonly string[]; index: DecorationIndex },
): { directory?: string; paths?: string[] } | null {
  switch (scope) {
    case "project":
      return {};
    case "open":
      return { paths: [...new Set(open)].sort() };
    case "changed":
      return { paths: uncommitted(index) };
    case "folder":
      return folder.trim() ? { directory: folder.trim() } : null;
  }
}
