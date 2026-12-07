import { ViewRenderer, type Page, type ViewHost, type ViewNode } from "@devforge/plugin-ui";
import { Spinner, toast } from "@devforge/ui";
import { useEffect, useMemo, useState } from "react";
import { useTranslation } from "react-i18next";

import { core } from "../dfp.ts";
import { errorText } from "../errors.ts";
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
  const { t } = useTranslation();
  const [info, setInfo] = useState<ViewInfo | null>(null);
  const [error, setError] = useState<unknown>(null);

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
      runAction: (action) => void call("actions/run", { id: action }).catch(report),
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
  }, [info, window, t]);

  if (error) return <p className="p-3 text-xs text-danger">{errorText(error)}</p>;
  if (!host || !info) {
    return (
      <div className="flex flex-1 items-center justify-center">
        <Spinner className="size-4" />
      </div>
    );
  }
  return <ViewRenderer host={host} view={info.root} />;
}
