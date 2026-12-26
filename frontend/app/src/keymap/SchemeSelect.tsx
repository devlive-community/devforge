// The picker of the key scheme: the platform's own keys and the schemes plugins contribute.

import { Select, toast } from "@devforge/ui";
import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";

import { core, follow } from "../dfp.ts";
import { errorText } from "../errors.ts";
import { loadNamespaces, pluginText } from "../i18n.ts";
import type { KeymapView, KeyScheme } from "./view.ts";

const DEFAULT = "default";

export function SchemeSelect({ value, disabled, onChange }: { value: unknown; disabled: boolean; onChange: (value: string) => void }) {
  const { t } = useTranslation();
  const [schemes, setSchemes] = useState<KeyScheme[]>([]);

  useEffect(() => {
    let live = true;
    const load = async () => {
      const client = await core();
      if (!client) return;
      try {
        const { schemes: found } = await client.request<KeymapView>("keymap/get");
        await loadNamespaces(client, [...new Set(found.map((scheme) => scheme.plugin))]);
        if (live) setSchemes(found);
      } catch (reason) {
        toast({ title: errorText(reason), tone: "danger" });
      }
    };
    // Plugins that come and go change the menus too.
    const stop = follow("menus/changed", () => void load());
    void load();
    return () => {
      live = false;
      stop();
    };
  }, []);

  const options = [
    { value: DEFAULT, label: t("settings.appearance.keymapDefault") },
    ...schemes.map((scheme) => ({ value: scheme.id, label: pluginText(scheme.plugin, scheme.label) })),
  ];
  // A scheme whose plugin is gone shows as the platform's keys, which are what applies.
  const current = typeof value === "string" && options.some((option) => option.value === value) ? value : DEFAULT;
  return <Select aria-label={t("keymap.scheme")} value={current} disabled={disabled} onValueChange={onChange} options={options} className="w-56" />;
}
