// The rows of a hierarchy as its tree is opened: each node's children are asked when it opens.

import type { HierarchyItem, Target } from "@devforge/editor";

/** What is known of what is under a node. */
export type Children = HierarchyItem[] | "loading" | "failed";

export interface HierarchyRow {
  /** The node's place in the tree: its index among its siblings, then theirs up to the top. */
  key: string;
  item: HierarchyItem;
  depth: number;
  /** `leaf` when it is known to have nothing under it. */
  state: "collapsed" | "expanded" | "loading" | "failed" | "leaf";
}

/** The rows shown: the top items, and under each open node what is known to be under it. */
export function hierarchyRows(
  roots: HierarchyItem[],
  expanded: ReadonlySet<string>,
  children: Readonly<Record<string, Children>>,
): HierarchyRow[] {
  const rows: HierarchyRow[] = [];
  const add = (items: HierarchyItem[], parent: string, depth: number) => {
    items.forEach((item, index) => {
      const key = parent === "" ? `${index}` : `${parent}/${index}`;
      const known = children[key];
      const open = expanded.has(key);
      const state: HierarchyRow["state"] =
        Array.isArray(known) && known.length === 0
          ? "leaf"
          : !open
            ? "collapsed"
            : known === "loading" || known === undefined
              ? "loading"
              : known === "failed"
                ? "failed"
                : "expanded";
      rows.push({ key, item, depth, state });
      // A node is under itself only once: a recursive call opens no further.
      if (state === "expanded" && Array.isArray(known) && !repeats(rows, depth, item)) add(known, key, depth + 1);
    });
  };
  add(roots, "", 0);
  return rows;
}

/** Whether `item` is already among the rows above it on its path. */
function repeats(rows: HierarchyRow[], depth: number, item: HierarchyItem): boolean {
  let level = depth;
  for (let i = rows.length - 2; i >= 0 && level > 0; i--) {
    const row = rows[i]!;
    if (row.depth !== level - 1) continue;
    level = row.depth;
    if (row.item.name === item.name && samePlace(row.item.target, item.target)) return true;
  }
  return false;
}

function samePlace(a: Target | undefined, b: Target | undefined): boolean {
  return (
    a !== undefined &&
    b !== undefined &&
    a.path === b.path &&
    a.range.start.line === b.range.start.line &&
    a.range.start.character === b.range.start.character
  );
}

/** The key of the node above the one at `key`; `null` for a top one. */
export function parentKey(key: string): string | null {
  const cut = key.lastIndexOf("/");
  return cut < 0 ? null : key.slice(0, cut);
}

/** Where a row opens: a caller's or callee's first call, else the item's declaration. */
export function rowTarget(item: HierarchyItem): Target | undefined {
  return item.calls?.[0] ?? item.target;
}
