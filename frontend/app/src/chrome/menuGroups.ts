// Menus put together from parts.
import type { MenuEntry } from "@devforge/ui";

/** `menu` with `added` as a group of its own after the first one. */
export function withGroup(menu: MenuEntry[], added: MenuEntry[]): MenuEntry[] {
  if (added.length === 0) return menu;
  const separator: MenuEntry = { kind: "separator" };
  const end = menu.findIndex((entry) => entry.kind === "separator");
  if (end < 0) return menu.length > 0 ? [...menu, separator, ...added] : added;
  return [...menu.slice(0, end), separator, ...added, ...menu.slice(end)];
}
