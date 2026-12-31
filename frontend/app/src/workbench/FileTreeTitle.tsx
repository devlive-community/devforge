// What the title bar of a tool window with the project's files has: New, showing the opened
// file, opening and closing folders, and the options the tree's view names (`options`: settings
// of its plugin, each turned on and off or chosen here as in the settings dialog).

import { fileTree, revealPath, type ViewNode } from "@devforge/plugin-ui";
import { IconButton, toast, type MenuEntry } from "@devforge/ui";
import { ChevronsDownUp, ChevronsUpDown, EllipsisVertical, LocateFixed, Plus } from "lucide-react";
import { useEffect, useState, type MouseEvent } from "react";
import { useTranslation } from "react-i18next";

import { boot } from "../boot.ts";
import { openContextMenu, openMenu } from "../chrome/contextMenu.tsx";
import { core } from "../dfp.ts";
import { activeTab } from "../editor/layout.ts";
import { useEditor } from "../editor/store.ts";
import { errorText } from "../errors.ts";
import i18n, { pluginText } from "../i18n.ts";
import { saveSetting, useSettings } from "../settings/store.ts";
import { fileTreeOf } from "./selectIn.ts";

/** Whether the opened file is always selected in the tree. */
export const SELECT_OPENED = "editor.selectOpened";

interface OptionPage {
  plugin: string;
  properties: { key: string; value: unknown; locked: boolean; schema: { type?: string; title?: string; enum?: unknown[]; "x-enumTitles"?: string[] } }[];
}

const report = (reason: unknown) => toast({ title: errorText(reason), tone: "danger" });
const save = (key: string, value: unknown) => void saveSetting(key, value).catch(report);

/** The settings `keys` as entries of a menu, in that order. */
export function optionEntries(pages: OptionPage[], keys: readonly string[]): MenuEntry[] {
  return keys.flatMap((key): MenuEntry[] => {
    const page = pages.find((one) => one.properties.some((property) => property.key === key));
    const property = page?.properties.find((one) => one.key === key);
    if (!page || !property) return [];
    const { schema, value, locked: disabled } = property;
    const label = pluginText(page.plugin, schema.title ?? key);
    if (schema.enum) {
      const children = schema.enum.map((choice, index): MenuEntry => {
        const title = schema["x-enumTitles"]?.[index];
        return { kind: "item", id: `${key}:${String(choice)}`, label: title ? pluginText(page.plugin, title) : String(choice), checked: choice === value, disabled, onSelect: () => save(key, choice) };
      });
      return [{ kind: "submenu", id: key, label, children }];
    }
    return [{ kind: "item", id: key, label, checked: value === true, disabled, onSelect: () => save(key, value !== true) }];
  });
}

/** Under the button that was clicked. */
const below = (event: MouseEvent<HTMLElement>) => {
  const box = event.currentTarget.getBoundingClientRect();
  return { x: box.left, y: box.bottom + 2 };
};

/** Follows the opened file in the trees that show files, while the setting is on. */
export function followOpened(): void {
  const path = () => activeTab(useEditor.getState().layout)?.document.path ?? null;
  const on = () => useSettings.getState().values[SELECT_OPENED] === true;
  let last: string | null = null;
  const follow = () => {
    const now = on() ? path() : null;
    if (now === last) return;
    last = now;
    // Only a tree on screen follows: a closed window stays closed.
    if (now && fileTree()) revealPath(now);
  };
  useEditor.subscribe(follow);
  useSettings.subscribe(follow);
}

export function FileTreeTitle({ window }: { window: string }) {
  const { t } = useTranslation();
  const [tree, setTree] = useState<Extract<ViewNode, { type: "tree" }> | null>(null);
  const opened = useEditor((state) => activeTab(state.layout)?.document.path ?? null);
  useEffect(() => {
    let live = true;
    void fileTreeOf(window).then((found) => live && setTree(found));
    return () => {
      live = false;
    };
  }, [window]);
  if (!tree) return null;

  const create = (event: MouseEvent<HTMLElement>, group: string) => {
    const view = boot().view;
    const selected = fileTree()?.selected();
    // Nothing is made in libraries: there it goes to the project's folder.
    const item = selected && selected.fixed !== true ? selected : (view.kind === "project" ? { path: view.project.path, kind: "dir" } : null);
    if (!item) return;
    void openContextMenu(group, below(event), { context: { "item.path": item.path, "item.kind": item.kind, "item.several": false }, args: { item, items: [item] } }, false, null, {
      label: t("workbench.fileTree.findKind"),
      nothing: t("workbench.fileTree.noKind"),
    });
  };
  const options = async (event: MouseEvent<HTMLElement>) => {
    const at = below(event);
    try {
      const client = await core();
      const pages = (await client?.request<OptionPage[]>("settings/all")) ?? [];
      const always: MenuEntry = {
        kind: "item",
        id: SELECT_OPENED,
        label: i18n.t("settings.editor.selectOpened"),
        checked: useSettings.getState().values[SELECT_OPENED] === true,
        onSelect: () => save(SELECT_OPENED, useSettings.getState().values[SELECT_OPENED] !== true),
      };
      const own = optionEntries(pages, tree.options ?? []);
      openMenu(at, own.length > 0 ? [always, { kind: "separator" }, ...own] : [always]);
    } catch (reason) {
      report(reason);
    }
  };
  return (
    <>
      {tree.create && <IconButton size="sm" label={t("workbench.fileTree.new")} icon={<Plus size={14} />} onClick={(event) => create(event, tree.create as string)} />}
      <IconButton size="sm" label={t("workbench.fileTree.locate")} icon={<LocateFixed size={14} />} disabled={!opened} onClick={() => opened && revealPath(opened)} />
      <IconButton size="sm" label={t("workbench.fileTree.expand")} icon={<ChevronsUpDown size={14} />} onClick={() => fileTree()?.expand()} />
      <IconButton size="sm" label={t("workbench.fileTree.collapse")} icon={<ChevronsDownUp size={14} />} onClick={() => fileTree()?.collapse()} />
      <IconButton size="sm" label={t("workbench.fileTree.options")} icon={<EllipsisVertical size={14} />} onClick={(event) => void options(event)} />
    </>
  );
}
