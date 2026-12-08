// The theme picker: the platform's themes and those plugins contribute (`themes/list`).

import { Select, toast } from "@devforge/ui";
import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";

import { core } from "../dfp.ts";
import { errorText } from "../errors.ts";
import { loadNamespaces, pluginText } from "../i18n.ts";

interface ThemeInfo {
  id: string;
  plugin: string;
  label: string;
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

  useEffect(() => {
    let live = true;
    let stop: (() => void) | undefined;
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
    void core()?.then((client) => {
      stop = client.subscribe("themes/changed", () => void load());
    });
    void load();
    return () => {
      live = false;
      stop?.();
    };
  }, []);

  const options = [
    ...PLATFORM.map((option) => ({ value: option.value, label: t(option.label) })),
    ...themes.map((theme) => ({ value: theme.id, label: pluginText(theme.plugin, theme.label) })),
  ];
  // A theme whose plugin is gone shows as the system's, which is what applies.
  const current = typeof value === "string" && options.some((option) => option.value === value) ? value : "system";
  return <Select value={current} disabled={disabled} onValueChange={onChange} options={options} className="w-56" />;
}
