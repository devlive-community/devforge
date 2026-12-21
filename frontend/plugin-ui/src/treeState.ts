// What a tree keeps for the window's project: its open folders and its selected item.

/** The open folders and selected item a tree kept, read leniently: what is not as written is left out. */
export function keptTree(kept: unknown): { expanded: string[]; selected: string | null } {
  const value = (kept !== null && typeof kept === "object" ? kept : {}) as { expanded?: unknown; selected?: unknown };
  const expanded = Array.isArray(value.expanded) ? value.expanded.filter((k): k is string => typeof k === "string") : [];
  return { expanded, selected: typeof value.selected === "string" ? value.selected : null };
}
