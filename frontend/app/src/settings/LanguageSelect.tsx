// The language picker: following the system, or one of the languages the installed language
// packs provide (`i18n/state`), each named in itself. English is always there.

import { Select, toast } from "@devforge/ui";
import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";

import { core } from "../dfp.ts";
import { errorText } from "../errors.ts";
import type { I18nState } from "../i18n.ts";

export function LanguageSelect({ value, disabled, onChange }: { value: unknown; disabled: boolean; onChange: (value: string) => void }) {
  const { t } = useTranslation();
  const [available, setAvailable] = useState<I18nState["available"]>([]);

  useEffect(() => {
    let live = true;
    let stop: (() => void) | undefined;
    const load = async () => {
      const client = await core();
      if (!client) return;
      try {
        const state = await client.request<I18nState>("i18n/state");
        if (live) setAvailable(state.available);
      } catch (reason) {
        toast({ title: errorText(reason), tone: "danger" });
      }
    };
    // Installing or removing a language pack changes the choices.
    void core()?.then((client) => {
      stop = client.subscribe("i18n/changed", () => void load());
    });
    void load();
    return () => {
      live = false;
      stop?.();
    };
  }, []);

  const options = [
    { value: "system", label: t("settings.appearance.languageSystem") },
    ...available.map((language) => ({ value: language.locale, label: language.nativeName || language.locale })),
  ];
  // A language whose pack is gone shows as the system's, which is what applies.
  const current = typeof value === "string" && options.some((option) => option.value === value) ? value : "system";
  return <Select value={current} disabled={disabled} onValueChange={onChange} options={options} className="w-56" />;
}
