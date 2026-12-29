// Menus put together from parts.
import type { MenuEntry } from "@devforge/ui";

import type { MenuNode } from "./menu.ts";

/** `menu` with `added` as a group of its own after the first one. */
export function withGroup(menu: MenuEntry[], added: MenuEntry[]): MenuEntry[] {
  if (added.length === 0) return menu;
  const separator: MenuEntry = { kind: "separator" };
  const end = menu.findIndex((entry) => entry.kind === "separator");
  if (end < 0) return menu.length > 0 ? [...menu, separator, ...added] : added;
  return [...menu.slice(0, end), separator, ...added, ...menu.slice(end)];
}

/** `menu` without the actions `ids`, and without the separators that leaves with nothing between. */
export function without(menu: MenuNode[], ids: readonly string[]): MenuNode[] {
  if (ids.length === 0) return menu;
  const kept = menu.filter((node) => node.kind !== "action" || !ids.includes(node.id));
  return kept.filter((node, index) => {
    if (node.kind !== "separator") return true;
    const next = kept[index + 1];
    return index > 0 && next !== undefined && next.kind !== "separator";
  });
}
