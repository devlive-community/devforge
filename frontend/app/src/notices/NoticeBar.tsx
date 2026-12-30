// Notices plugins show at the top of the editor area (crates/app/devforge-desktop/src/plugin_notices.rs).

import { Banner, Button, toast } from "@devforge/ui";
import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";

import { core } from "../dfp.ts";
import { errorText } from "../errors.ts";
import { loadNamespaces, pluginText } from "../i18n.ts";
import { openPluginSettings, openSettings } from "../settings/store.ts";

interface NoticeAction {
  id: string;
  label: string;
  primary: boolean;
  /** A settings page to open instead of telling the plugin. */
  settings?: string;
}

interface Notice {
  plugin: string;
  id: string;
  tone: "info" | "warning" | "danger";
  message: string;
  params: Record<string, unknown>;
  actions: NoticeAction[];
  /** Whether a button leads to the plugin's settings. */
  ownSettings: boolean;
}

async function call<T>(method: string, params: unknown = null): Promise<T | undefined> {
  const client = await core();
  if (!client) return undefined;
  try {
    return await client.request<T>(method, params);
  } catch (reason) {
    toast({ title: errorText(reason), tone: "danger" });
    return undefined;
  }
}

/** The window's notices, newest at the bottom; the core says when they change. */
export function NoticeBar() {
  const { t } = useTranslation();
  const [notices, setNotices] = useState<Notice[]>([]);

  useEffect(() => {
    let stop: (() => void) | undefined;
    let live = true;
    const load = async () => {
      const client = await core();
      const found = await call<Notice[]>("notices/list");
      if (!found || !live) return;
      // The texts are the plugins' own: their messages load before the notices show.
      if (client) await loadNamespaces(client, found.map((notice) => notice.plugin));
      if (live) setNotices(found);
    };
    void core()?.then((client) => {
      if (live) stop = client.subscribe("notices/changed", () => void load());
    });
    void load();
    return () => {
      live = false;
      stop?.();
    };
  }, []);

  if (notices.length === 0) return null;
  return (
    <div className="shrink-0">
      {notices.map((notice) => (
        <Banner
          key={`${notice.plugin}/${notice.id}`}
          tone={notice.tone}
          closeLabel={t("common.close")}
          onClose={() => void call("notices/dismiss", { plugin: notice.plugin, id: notice.id })}
          actions={[...notice.actions.map((action) => (
            <Button
              key={action.id}
              size="sm"
              variant={action.primary ? "primary" : "secondary"}
              onClick={() =>
                action.settings
                  ? openSettings(action.settings)
                  : void call("notices/act", { plugin: notice.plugin, id: notice.id, action: action.id })
              }
            >
              {pluginText(notice.plugin, action.label, notice.params)}
            </Button>
          )), ...(notice.ownSettings ? [
            <Button key="own-settings" size="sm" variant="secondary" onClick={() => void openPluginSettings(notice.plugin)}>
              {t("places.absent.settings")}
            </Button>,
          ] : [])]}
        >
          {pluginText(notice.plugin, notice.message, notice.params)}
        </Banner>
      ))}
    </div>
  );
}
