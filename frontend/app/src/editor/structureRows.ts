// The file structure popup's rows: an outline flattened and filtered. Kept free of page APIs
// so it can be tested.

import type { OutlineNode } from "@devforge/editor";

/** One row: an outline node with its depth. */
export interface StructureRow {
  name: string;
  detail: string | null;
  kind: string;
  depth: number;
  from: number;
}

/** The outline as rows, parents before their children. */
export function flatten(nodes: OutlineNode[], depth = 0, rows: StructureRow[] = []): StructureRow[] {
  for (const node of nodes) {
    rows.push({ name: node.name, detail: node.detail, kind: node.kind, depth, from: node.at ?? node.from });
    flatten(node.children, depth + 1, rows);
  }
  return rows;
}

/** The rows whose name or detail holds `query`, ignoring case; all of them for no query. */
export function filterRows(rows: StructureRow[], query: string): StructureRow[] {
  const wanted = query.trim().toLowerCase();
  if (!wanted) return rows;
  return rows.filter((row) => row.name.toLowerCase().includes(wanted) || (row.detail ?? "").toLowerCase().includes(wanted));
}
