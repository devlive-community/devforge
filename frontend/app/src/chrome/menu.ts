// The main menu as the core resolves it for this window (crates/app/devforge-desktop/src/menus.rs).

import { performInEditor } from "@devforge/editor";
import type { MenuEntry, TopMenu } from "@devforge/ui";
import { toast } from "@devforge/ui";
import type { ReactNode } from "react";
import { create } from "zustand";

import { core } from "../dfp.ts";
import { runAction } from "../editor/saving.ts";
import { errorText } from "../errors.ts";
import { inShell, shellWindow } from "../shell.ts";
import { formatKeybinding } from "./format.ts";
import { FILE_COMMAND, FILE_PANE, OWN_UNDO } from "../editor/filePanes.ts";

export type MenuNode =
  | {
      kind: "action";
      id: string;
      plugin: string;
      text: string;
      role: string | null;
      enabled: boolean;
      keybinding: string | null;
      icon?: string;
    }
  | { kind: "submenu"; id: string; plugin: string; text: string; children: MenuNode[] }
  | { kind: "separator" };

export const useMainMenu = create<{ nodes: MenuNode[] }>()(() => ({ nodes: [] }));

async function refresh(): Promise<void> {
  const client = await core();
  if (!client) return;
  try {
    useMainMenu.setState({ nodes: await client.request<MenuNode[]>("menus/main") });
  } catch (reason) {
    console.warn("loading the menu failed", reason);
  }
}

/** Loads the menu and follows its changes. */
export async function connectMenu(): Promise<void> {
  const client = await core();
  client?.subscribe("menus/changed", () => void refresh());
  await refresh();
}

/** Carries out what the system's menu bar leaves to the page, where there is no menu in it. */
export async function connectMenuRoles(): Promise<void> {
  const client = await core();
  client?.subscribe("menus/role", (params) => performRole((params as { role: string }).role));
}

/** Undoes in the file whose own editor (`FilePane`) has the focus, outside its text fields. */
function performInFile(role: "undo" | "redo"): boolean {
  const at = document.activeElement;
  if (at?.matches(OWN_UNDO)) return false;
  const pane = at && at !== document.body ? at.closest(FILE_PANE) : [...document.querySelectorAll<HTMLElement>(FILE_PANE)].find((one) => one.offsetParent);
  return pane ? !pane.dispatchEvent(new CustomEvent(FILE_COMMAND, { detail: role, cancelable: true })) : false;
}

/** Carries out a role: editing in the focused field, or window management. */
export function performRole(role: string): void {
  switch (role) {
    case "undo":
    case "redo":
    case "selectAll":
      if (performInEditor(role, document.activeElement)) return;
      if (role !== "selectAll" && performInFile(role)) return;
      document.execCommand(role);
      return;
    case "cut":
    case "copy":
    case "paste":
      // The system's own editing commands on whatever has focus.
      document.execCommand(role);
      return;
    case "minimize":
      if (inShell()) void shellWindow().minimize();
      return;
    case "zoom":
      if (inShell()) void shellWindow().toggleMaximize();
      return;
    default:
      console.warn("unknown menu role", role);
  }
}

async function run(id: string): Promise<void> {
  const client = await core();
  if (!client) return;
  try {
    await runAction(id, () => client.request("actions/run", { id }));
  } catch (reason) {
    toast({ title: errorText(reason), tone: "danger" });
  }
}

/** The menu's entries for `nodes`; `runAction` runs an action that is not a role, `picture` draws a named icon. */
export function entries(nodes: MenuNode[], mac: boolean, runAction: (id: string) => void = (id) => void run(id), picture?: (name: string) => ReactNode): MenuEntry[] {
  return nodes.map((node): MenuEntry => {
    switch (node.kind) {
      case "separator":
        return { kind: "separator" };
      case "submenu":
        return { kind: "submenu", id: node.id, label: node.text, children: entries(node.children, mac, runAction, picture) };
      case "action": {
        const role = node.role;
        return {
          kind: "item",
          id: node.id,
          label: node.text,
          shortcut: node.keybinding ? formatKeybinding(node.keybinding, mac) : undefined,
          disabled: !node.enabled,
          icon: node.icon ? picture?.(node.icon) : undefined,
          onSelect: role ? () => performRole(role) : () => runAction(node.id),
        };
      }
    }
  });
}

/** The top-level menus for the menu bar component. */
export function topMenus(nodes: MenuNode[], mac: boolean): TopMenu[] {
  return nodes.flatMap((node) =>
    node.kind === "submenu" ? [{ id: node.id, label: node.text, children: entries(node.children, mac) }] : [],
  );
}
