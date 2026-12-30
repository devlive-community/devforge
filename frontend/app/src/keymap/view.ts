// The keymap page's data (`keymap/get`) and what the page works out from it; kept free of page
// APIs so it can be tested.

import { formatKeybinding } from "../chrome/format.ts";

export interface KeymapAction {
  id: string;
  plugin: string;
  text: string;
  /** The menus it sits in, e.g. `File` or `Project View › New`; empty if in none. */
  location: string;
  keybindings: string[];
  defaults: string[];
  customized: boolean;
}

export interface Conflict {
  sequence: string;
  actions: string[];
}

/** Other default keys, which a plugin contributes. */
export interface KeyScheme {
  id: string;
  plugin: string;
  label: string;
}

export interface KeymapView {
  schemes: KeyScheme[];
  /** The one whose keys apply; `default` for the platform's own. */
  scheme: string;
  actions: KeymapAction[];
  conflicts: Conflict[];
}

/** Whether one of two sequences is the other or its start, so not both can run. */
export function clash(a: string, b: string): boolean {
  return a === b || b.startsWith(`${a} `) || a.startsWith(`${b} `);
}

/** The other actions `sequence` would clash with if `action` had it. */
export function clashes(actions: readonly KeymapAction[], action: string, sequence: string): KeymapAction[] {
  return actions.filter((other) => other.id !== action && other.keybindings.some((keys) => clash(keys, sequence)));
}

/** What to call `action` in a sentence: with its menus when another has the same name. */
export function nameOf(actions: readonly KeymapAction[], action: KeymapAction): string {
  const shared = actions.some((other) => other.id !== action.id && other.text === action.text);
  return shared && action.location ? `${action.text} (${action.location})` : action.text;
}

/** The actions whose text, menus, id or keys contain `query`, ignoring case. */
export function filterActions(actions: readonly KeymapAction[], query: string, mac: boolean): KeymapAction[] {
  const needle = query.trim().toLowerCase();
  if (!needle) return [...actions];
  return actions.filter((action) =>
    [action.text, action.location, action.id, ...action.keybindings.flatMap((keys) => [keys, formatKeybinding(keys, mac)])].some(
      (text) => text.toLowerCase().includes(needle),
    ),
  );
}

/** The sequences of `action` that clash with another action's. */
export function conflicting(view: Pick<KeymapView, "actions" | "conflicts">, action: string): Set<string> {
  const found = new Set<string>();
  const own = view.actions.find((a) => a.id === action)?.keybindings ?? [];
  for (const conflict of view.conflicts) {
    if (!conflict.actions.includes(action)) continue;
    for (const keys of own) if (clash(keys, conflict.sequence)) found.add(keys);
  }
  return found;
}
