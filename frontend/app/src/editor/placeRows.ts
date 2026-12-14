// The places a jump found, as the picker lists them.

import type { Target } from "@devforge/editor";

export interface PlaceRow {
  target: Target;
  /** The file's name. */
  name: string;
  /** The folder it is in. */
  folder: string;
  /** One-based. */
  line: number;
  preview: string;
}

/** One row per place, by file then line, a place found twice shown once. */
export function placeRows(targets: Target[]): PlaceRow[] {
  const seen = new Set<string>();
  const rows: PlaceRow[] = [];
  for (const target of targets) {
    const { line, character } = target.range.start;
    const key = `${target.path}\n${line}\n${character}`;
    if (seen.has(key)) continue;
    seen.add(key);
    const cut = Math.max(target.path.lastIndexOf("/"), target.path.lastIndexOf("\\"));
    rows.push({
      target,
      name: target.path.slice(cut + 1),
      folder: cut < 0 ? "" : target.path.slice(0, cut),
      line: line + 1,
      preview: target.preview ?? "",
    });
  }
  return rows.sort((a, b) => a.target.path.localeCompare(b.target.path) || a.line - b.line);
}
