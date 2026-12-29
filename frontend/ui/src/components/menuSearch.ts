// Finding items of a menu by their names.

import type { MenuEntry } from "./MenuBar.tsx";

type Item = Extract<MenuEntry, { kind: "item" }>;

/**
 * The items of `entries` whose name has every word of `query`, those of submenus among them
 * (found by the submenu's name too), the names that start with it first; all of `entries`
 * without a query.
 */
export function matching(entries: MenuEntry[], query: string): MenuEntry[] {
  const words = query.trim().toLowerCase().split(/\s+/).filter(Boolean);
  if (words.length === 0) return entries;
  const found: { item: Item; at: number }[] = [];
  const visit = (level: MenuEntry[], above: string) => {
    for (const entry of level) {
      if (entry.kind === "submenu") visit(entry.children, `${above} ${entry.label}`);
      else if (entry.kind === "item") {
        const [name, full] = [entry.label.toLowerCase(), `${entry.label} ${above}`.toLowerCase()];
        if (words.every((word) => full.includes(word))) found.push({ item: entry, at: name.startsWith(words[0] as string) ? 0 : name.includes(words[0] as string) ? 1 : 2 });
      }
    }
  };
  visit(entries, "");
  return found.sort((a, b) => a.at - b.at).map(({ item }) => item);
}
