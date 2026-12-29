// The picker of file icons: the sets plugins contribute, or the platform's own.

import { Select, toast } from "@devforge/ui";
import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";

import { core, follow } from "../dfp.ts";
import { errorText } from "../errors.ts";
import { chosen, type IconThemeInfo } from "../files/fileIcons.ts";
import { loadNamespaces, pluginText } from "../i18n.ts";

export function IconThemeSelect({ value, disabled, onChange }: { value: unknown; disabled: boolean; onChange: (value: string) => void }) {
  const { t } = useTranslation();
  const [sets, setSets] = useState<IconThemeInfo[]>([]);
  useEffect(() => {
    let live = true;
    const load = async () => {
      const client = await core();
      if (!client) return;
      try {
        const found = await client.request<IconThemeInfo[]>("iconThemes/list");
        await loadNamespaces(client, [...new Set(found.map((one) => one.plugin))]);
        if (live) setSets(found);
      } catch (reason) {
        toast({ title: errorText(reason), tone: "danger" });
      }
    };
    const stop = follow("iconThemes/changed", () => void load());
    void load();
    return () => {
      live = false;
      stop();
    };
  }, []);
  const options = [
    ...sets.map((one) => ({ value: one.id, label: pluginText(one.plugin, one.label) })),
    { value: "none", label: t("settings.appearance.iconsPlain") },
  ];
  // What `auto` comes to is what shows.
  return <Select value={chosen(value, sets)?.id ?? "none"} disabled={disabled} onValueChange={onChange} options={options} className="w-56" />;
}
