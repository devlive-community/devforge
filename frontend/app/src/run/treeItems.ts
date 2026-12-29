// What the file or folder of the project view a menu was opened on can run, as entries of that
// menu (`run/items`, crates/app/devforge-desktop/src/run_items.rs).
import { type MenuEntry, toast } from "@devforge/ui";
import i18next from "i18next";

import type { RunMode } from "./model.ts";
import { call, runAt } from "./store.ts";

export interface RunItem {
  name: string;
  type: string;
  tests: boolean;
  debuggable: boolean;
  coverable: boolean;
  line: number;
}

/** How long the menu waits to know what is there; it opens without the details after that. */
const PATIENCE = 1000;

const start = (path: string, item: RunItem, mode: RunMode) => void runAt({ path, line: item.line, type: item.type, mode });

/** The entries that run, debug and measure `item`. */
function modes(path: string, item: RunItem, label: (mode: RunMode) => string): MenuEntry[] {
  const entry = (mode: RunMode): MenuEntry => ({
    kind: "item",
    id: `run-item:${mode}:${item.type}:${item.name}`,
    label: label(mode),
    onSelect: () => start(path, item, mode),
  });
  return [entry("run"), ...(item.debuggable ? [entry("debug")] : []), ...(item.coverable ? [entry("coverage")] : [])];
}

/** The entries for `items`, found in what is at `path`: of one directly, of more in a menu each. */
export function entriesOf(path: string, items: RunItem[]): MenuEntry[] {
  const [first] = items;
  if (!first) return [];
  if (items.length === 1) return modes(path, first, (mode) => i18next.t(`run.here.${mode}`, { name: first.name }));
  return items.map((item) => ({
    kind: "submenu",
    id: `run-item:${item.type}:${item.name}`,
    label: i18next.t("run.here.run", { name: item.name }),
    children: modes(path, item, (mode) => i18next.t(`run.modes.${mode}`)),
  }));
}

/** What to add to a menu for `path`. Asked at once, and never keeps the menu waiting for long. */
export async function treeEntries(path: string): Promise<MenuEntry[]> {
  const asked = call<RunItem[]>("run/items", { path }).catch(() => []);
  const late = new Promise<null>((done) => setTimeout(() => done(null), PATIENCE));
  const items = await Promise.race([asked, late]);
  if (items) return entriesOf(path, items);
  // A plugin is still starting: whether something is here shows once it was chosen.
  const name = path.split(/[/\\]/).pop() ?? path;
  return (["run", "debug"] as const).map((mode) => ({
    kind: "item",
    id: `run-item:later:${mode}`,
    label: i18next.t(`run.here.${mode}`, { name }),
    onSelect: () =>
      void asked.then(([first]) => {
        if (first) start(path, first, mode);
        else toast({ title: i18next.t("errors.run.here.nothing") });
      }),
  }));
}
