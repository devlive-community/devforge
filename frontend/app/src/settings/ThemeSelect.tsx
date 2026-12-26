// The theme picker: the platform's themes, those plugins contribute (`themes/list`), and the
// user's own, made of files for other editors.

import { Button, IconButton, Select, toast } from "@devforge/ui";
import { Trash2 } from "lucide-react";
import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";

import type { DfpClient } from "@devforge/protocol";

import { core, follow } from "../dfp.ts";
import { errorText } from "../errors.ts";
import { loadNamespaces, pluginText } from "../i18n.ts";

interface ThemeInfo {
  id: string;
  plugin: string;
  label: string;
  /** What one of the user's own is called. */
  name: string | null;
  base: "light" | "dark";
}

/** The platform's own choices, before the contributed themes. */
const PLATFORM = [
  { value: "system", label: "settings.appearance.themeSystem" },
  { value: "light", label: "settings.appearance.themeLight" },
  { value: "dark", label: "settings.appearance.themeDark" },
] as const;

export function ThemeSelect({ value, disabled, onChange }: { value: unknown; disabled: boolean; onChange: (value: string) => void }) {
  const { t } = useTranslation();
  const [themes, setThemes] = useState<ThemeInfo[]>([]);
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    let live = true;
    const load = async () => {
      const client = await core();
      if (!client) return;
      try {
        const found = await client.request<ThemeInfo[]>("themes/list");
        await loadNamespaces(client, [...new Set(found.map((theme) => theme.plugin))]);
        if (live) setThemes(found);
      } catch (reason) {
        toast({ title: errorText(reason), tone: "danger" });
      }
    };
    const stop = follow("themes/changed", () => void load());
    void load();
    return () => {
      live = false;
      stop();
    };
  }, []);

  const options = [
    ...PLATFORM.map((option) => ({ value: option.value, label: t(option.label) })),
    ...themes.map((theme) => ({ value: theme.id, label: theme.name ?? pluginText(theme.plugin, theme.label) })),
  ];
  // A theme whose plugin is gone shows as the system's, which is what applies.
  const current = typeof value === "string" && options.some((option) => option.value === value) ? value : "system";
  const own = themes.find((theme) => theme.id === current && theme.name !== null);

  const attempt = async (work: (client: DfpClient) => Promise<void>) => {
    const client = await core();
    if (!client || busy) return;
    setBusy(true);
    try {
      await work(client);
    } catch (reason) {
      toast({ title: errorText(reason), tone: "danger" });
    } finally {
      setBusy(false);
    }
  };
  const add = () =>
    attempt(async (client) => {
      const { path } = await client.request<{ path: string | null }>("shell/pickFile", null);
      if (path) onChange(await client.request<string>("themes/import", { path }));
    });
  const remove = (id: string) =>
    attempt(async (client) => {
      await client.request("themes/remove", { id });
      onChange("system");
    });
  return (
    <div className="flex items-center gap-1.5">
      {own && (
        <IconButton size="sm" label={t("settings.appearance.themeRemove", { name: own.name ?? "" })} icon={<Trash2 size={13} />} disabled={disabled || busy} onClick={() => void remove(own.id)} />
      )}
      <Button size="sm" disabled={disabled || busy} onClick={() => void add()}>
        {t("settings.appearance.themeImport")}
      </Button>
      <Select value={current} disabled={disabled} onValueChange={onChange} options={options} className="w-56" />
    </div>
  );
}
