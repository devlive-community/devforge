// The capability routes: for each language with more than one provider, which one answers
// each capability (`language/routes`). The value is `{<language>: {<capability>: choice}}`.

import { Select, toast } from "@devforge/ui";
import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";

import { core } from "../dfp.ts";
import { errorText } from "../errors.ts";
import { loadNamespaces, pluginText } from "../i18n.ts";
import { withChoice } from "./schema.ts";

interface Provider {
  id: string;
  plugin: string;
  name: string;
  server: string;
}

interface Capability {
  id: string;
  providers: Provider[];
  choice: string;
}

interface Language {
  id: string;
  capabilities: Capability[];
}

const CAPABILITY_TITLES = {
  completion: "settings.languages.capability.completion",
  hover: "settings.languages.capability.hover",
  definition: "settings.languages.capability.definition",
  implementation: "settings.languages.capability.implementation",
  typeDefinition: "settings.languages.capability.typeDefinition",
  references: "settings.languages.capability.references",
  typeHierarchy: "settings.languages.capability.typeHierarchy",
  callHierarchy: "settings.languages.capability.callHierarchy",
  diagnostics: "settings.languages.capability.diagnostics",
} as const;

export function CapabilityRoutes({ value, disabled, onChange }: { value: unknown; disabled: boolean; onChange: (value: unknown) => void }) {
  const { t } = useTranslation();
  const [languages, setLanguages] = useState<Language[] | null>(null);

  useEffect(() => {
    let live = true;
    void (async () => {
      const client = await core();
      if (!client) return;
      try {
        const found = await client.request<{ languages: Language[] }>("language/routes");
        const plugins = found.languages.flatMap((l) => l.capabilities.flatMap((c) => c.providers.map((p) => p.plugin)));
        await loadNamespaces(client, [...new Set(plugins)]);
        if (live) setLanguages(found.languages);
      } catch (reason) {
        toast({ title: errorText(reason), tone: "danger" });
      }
    })();
    return () => {
      live = false;
    };
    // The choices shown come from `value`; the providers only change with plugins.
  }, []);

  if (!languages) return null;
  if (languages.length === 0) return <p className="w-72 text-xs text-fg-muted">{t("settings.languages.noServers")}</p>;
  return (
    <div className="flex w-80 flex-col gap-3">
      {languages.map((language) => (
        <div key={language.id} className="flex flex-col gap-1.5">
          <div className="font-mono text-xs text-fg">{language.id}</div>
          {language.capabilities.map((capability) => {
            const chosen = (value as Record<string, Record<string, string>> | null)?.[language.id]?.[capability.id] ?? "auto";
            const options = [
              { value: "auto", label: t("settings.languages.auto") },
              ...capability.providers.map((p) => ({ value: p.id, label: `${pluginText(p.plugin, p.name)} · ${p.server}` })),
              { value: "off", label: t("settings.languages.off") },
            ];
            return (
              <div key={capability.id} className="flex items-center justify-between gap-2">
                <span className="text-xs text-fg-muted">{capability.id in CAPABILITY_TITLES ? t(CAPABILITY_TITLES[capability.id as keyof typeof CAPABILITY_TITLES]) : capability.id}</span>
                <Select
                  value={options.some((o) => o.value === chosen) ? chosen : "auto"}
                  disabled={disabled}
                  onValueChange={(choice: string) => onChange(withChoice(value, language.id, capability.id, choice))}
                  options={options}
                  className="w-52"
                />
              </div>
            );
          })}
        </div>
      ))}
    </div>
  );
}
