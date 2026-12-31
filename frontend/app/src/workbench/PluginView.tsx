import { ViewRenderer, type Page, type ViewHost, type ViewNode } from "@devforge/plugin-ui";
import { Spinner, toast } from "@devforge/ui";
import { useEffect, useMemo, useState } from "react";
import { useTranslation } from "react-i18next";

import { openContextMenu } from "../chrome/contextMenu.tsx";
import { core } from "../dfp.ts";
import { runAction } from "../editor/saving.ts";
import { sizeText } from "../sizes.ts";
import { treeEntries } from "../run/treeItems.ts";
import { errorText } from "../errors.ts";
import { decorationClass } from "../files/decorationIndex.ts";
import { currentDecoration, useDecorations } from "../files/decorations.ts";
import { pluginText } from "../i18n.ts";

interface ViewInfo {
  plugin: string;
  root: ViewNode;
  actions: Record<string, string>;
}

async function call<T>(method: string, params: unknown): Promise<T> {
  const client = await core();
  if (!client) throw new Error("no core");
  return client.request<T>(method, params);
}

/** A plugin's declarative view for the tool window `window`. */
export function PluginView({ window }: { window: string }) {
  const { t, i18n } = useTranslation();
  const [info, setInfo] = useState<ViewInfo | null>(null);
  const [error, setError] = useState<unknown>(null);
  const [refresh, setRefresh] = useState(0);

  // The data behind the view changed (files on disk, a provider's state): load it again.
  useEffect(() => {
    let stop: (() => void) | undefined;
    let live = true;
    void core()?.then((client) => {
      if (!live) return;
      stop = client.subscribe("views/changed", (params) => {
        if ((params as { view?: unknown } | null)?.view === window) setRefresh((n) => n + 1);
      });
    });
    return () => {
      live = false;
      stop?.();
    };
  }, [window]);

  useEffect(() => {
    let live = true;
    call<ViewInfo>("views/get", { view: window }).then(
      (view) => live && setInfo(view),
      (reason: unknown) => live && setError(reason),
    );
    return () => {
      live = false;
    };
  }, [window]);

  const host = useMemo<ViewHost | null>(() => {
    if (!info) return null;
    const report = (reason: unknown) => toast({ title: errorText(reason), tone: "danger" });
    return {
      page: (node, parent, query, offset, limit) =>
        call<Page>("views/data", { view: window, node, parent, query, offset, limit }),
      invoke: (command, item) => void call("commands/run", { command, args: { item } }).catch(report),
      invokeAll: (command, item, items) => void call("commands/run", { command, args: { item, items } }).catch(report),
      runAction: (action) => void runAction(action, () => call("actions/run", { id: action })).catch(report),
      drop: (command, items, target) => void call("commands/run", { command, args: { items, target } }).catch(report),
      // Its plain fields are context keys (`item.kind`, `item.path`…) the menu's `when` sees.
      contextMenu: (menu, item, at, items) => {
        const context: Record<string, unknown> = { "item.several": items.length > 1 };
        for (const [key, value] of Object.entries(item)) {
          if (value === null || ["string", "number", "boolean"].includes(typeof value)) context[`item.${key}`] = value;
        }
        // A file or folder of the project may be something to run.
        const path = items.length === 1 && menu === "ProjectView.Popup" ? context["item.path"] : null;
        const more = typeof path === "string" ? treeEntries(path) : null;
        void openContextMenu(menu, at, { context, args: { item, items } }, false, more);
      },
      fileDetails: (size, modified) =>
        [size === null ? "" : sizeText(size), modified === null ? "" : new Intl.DateTimeFormat(i18n.language, { dateStyle: "short", timeStyle: "short" }).format(modified)].filter(Boolean).join(", "),
      place: (path) => call<{ open: string[]; path: string | null } | null>("libraries/find", { path }).catch(() => null),
      fileClass: (path) => decorationClass(currentDecoration(path)),
      onFileMarks: (listener) => useDecorations.subscribe((state, previous) => {
        if (state.index !== previous.index) listener();
      }),
      // Kept per project and per view and collection, so two views never share a state.
      state: (node) => call("views/state", { view: `${window}#${node}` }),
      saveState: (node, state) => void call("views/saveState", { view: `${window}#${node}`, state }).catch(() => undefined),
      actionText: (action) => pluginText(info.plugin, info.actions[action] ?? action),
      text: (key) => pluginText(info.plugin, key),
      hostText: {
        loading: t("view.loading"),
        failed: errorText,
        retry: t("view.retry"),
        expand: t("view.expand"),
        collapse: t("view.collapse"),
      },
    };
  }, [info, window, t, i18n.language]);

  if (error) return <p className="p-3 text-xs text-danger">{errorText(error)}</p>;
  if (!host || !info) {
    return (
      <div className="flex flex-1 items-center justify-center">
        <Spinner className="size-4" />
      </div>
    );
  }
  return <ViewRenderer host={host} view={info.root} refresh={refresh} />;
}
