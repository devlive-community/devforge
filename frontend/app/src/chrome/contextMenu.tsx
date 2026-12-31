// Context menus: the core resolves a menu group (`Editor.Popup`, `ProjectView.Popup`, …) for
// what it was opened on, and runs the chosen action with it (crates/app/devforge-desktop/src/menus.rs).

import { ContextMenu as Menu, type MenuEntry, type MenuSearch, toast } from "@devforge/ui";
import { ItemIcon } from "@devforge/plugin-ui";
import { useCallback } from "react";
import { create } from "zustand";

import { boot } from "../boot.ts";
import { core } from "../dfp.ts";
import { runAction } from "../editor/saving.ts";
import { errorText } from "../errors.ts";
import { entries, type MenuNode } from "./menu.ts";
import { withGroup, without } from "./menuGroups.ts";

/** What a context menu was opened on: keys its `when` conditions see, and the actions' args. */
export interface ContextTarget {
  /** Context keys such as `item.path` or `editor.language`. */
  context?: Record<string, unknown>;
  /** Passed to the command of the action chosen. */
  args?: unknown;
}

interface State {
  open: { at: { x: number; y: number }; entries: MenuEntry[]; keyboard: boolean; search?: MenuSearch | undefined } | null;
}

const useContextMenu = create<State>()(() => ({ open: null }));

const mac = boot().os === "macos";

/**
 * Opens the context menu `menu` at `at` (where the pointer was) for `target`. Nothing opens
 * when no action fits there. The entries `more` are a group of their own after the first, in place
 * of the actions `instead`; null leaves those. With `search`, a field above finds actions by their
 * names.
 */
export async function openContextMenu(
  menu: string,
  at: { x: number; y: number },
  target: ContextTarget = {},
  keyboard = false,
  more: Promise<MenuEntry[] | null> | null = null,
  search?: MenuSearch,
  instead: readonly string[] = [],
): Promise<void> {
  const client = await core();
  if (!client) return;
  try {
    const context = target.context ?? {};
    const [nodes, added] = await Promise.all([client.request<MenuNode[]>("menus/context", { menu, context }), more ?? []]);
    const run = (id: string) => {
      runAction(id, () => client.request("actions/run", { id, args: target.args ?? null, context })).catch((reason: unknown) => toast({ title: errorText(reason), tone: "danger" }));
    };
    const shown = withGroup(entries(added ? without(nodes, instead) : nodes, mac, run, (name) => <ItemIcon name={name} plain />), added ?? []);
    useContextMenu.setState({ open: shown.length > 0 ? { at, entries: shown, keyboard, search } : null });
  } catch (reason) {
    toast({ title: errorText(reason), tone: "danger" });
  }
}

/** Opens a menu of the page's own `entries` at `at`. */
export function openMenu(at: { x: number; y: number }, entries: MenuEntry[]): void {
  useContextMenu.setState({ open: { at, entries, keyboard: false } });
}

/** Where a context menu opens for `event`: the pointer, or the target's corner from the keyboard. */
export function menuPoint(event: { clientX: number; clientY: number; currentTarget: EventTarget | null }): {
  x: number;
  y: number;
} {
  if (event.clientX !== 0 || event.clientY !== 0) return { x: event.clientX, y: event.clientY };
  const box = event.currentTarget instanceof Element ? event.currentTarget.getBoundingClientRect() : null;
  return box ? { x: box.left + 8, y: box.top + 16 } : { x: 0, y: 0 };
}

/** The open context menu, if any; mounted once in the app. */
export function ContextMenuHost() {
  const open = useContextMenu((state) => state.open);
  const close = useCallback(() => useContextMenu.setState({ open: null }), []);
  if (!open) return null;
  return <Menu key={`${open.at.x},${open.at.y}`} entries={open.entries} at={open.at} keyboard={open.keyboard} search={open.search} onClose={close} />;
}
