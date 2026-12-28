// Selecting several rows of a tree: which rows are selected, and the keys that act on them.

/** The selected keys with the row the focus is on, and the row a range starts from. */
export interface Selection {
  /** Selected besides the row with the focus. */
  others: ReadonlySet<string>;
  anchor: string | null;
}

export const NOTHING: Selection = { others: new Set(), anchor: null };

/** The rows from `anchor` to `to`, in either direction. */
export function range(rows: readonly string[], anchor: string | null, to: number): ReadonlySet<string> {
  const from = anchor === null ? to : rows.indexOf(anchor);
  const start = from < 0 ? to : from;
  return new Set(rows.slice(Math.min(start, to), Math.max(start, to) + 1));
}

/**
 * Takes row `at` into the selection or out of it, `active` having the focus; returns the row
 * that has it then. The last selected row stays selected.
 */
export function toggled(rows: readonly string[], selection: Selection, active: number, at: number): { active: number; others: ReadonlySet<string> } {
  const all = new Set(selection.others);
  const [now, key] = [rows[active], rows[at]];
  if (now !== undefined) all.add(now);
  if (key === undefined) return { active, others: all };
  if (!all.has(key) || all.size === 1) return { active: at, others: all.add(key) };
  all.delete(key);
  if (at !== active) return { active, others: all };
  const next = rows.findIndex((row) => all.has(row));
  return { active: next < 0 ? at : next, others: all };
}

/** The command `keys` has for a press; the main modifier is Command on a Mac, else Control. */
export function pressed<T>(keys: Record<string, T>, event: { key: string; metaKey: boolean; ctrlKey: boolean; altKey: boolean; shiftKey: boolean }, mac: boolean): T | undefined {
  if (event.altKey || event.shiftKey) return undefined;
  const [mod, other] = mac ? [event.metaKey, event.ctrlKey] : [event.ctrlKey, event.metaKey];
  if (other) return undefined;
  // A Mac's keyboard has no Delete of its own but the one that says so, Backspace.
  if (mac && event.key === "Backspace") return keys["Delete"];
  return keys[mod ? `Mod+${event.key.toLowerCase()}` : event.key];
}
