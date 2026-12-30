// The capability routes: for each language with more than one provider, which one answers
// each capability (`language/routes`). The value is `{<language>: {<capability>: choice}}`.

import { Select, Switch, Tabs } from "@devforge/ui";
import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";

import { Loading } from "../chrome/Loading.tsx";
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
  signatureHelp: "settings.languages.capability.signatureHelp",
  inlayHints: "settings.languages.capability.inlayHints",
  rename: "settings.languages.capability.rename",
  move: "settings.languages.capability.move",
  extract: "settings.languages.capability.extract",
  inline: "settings.languages.capability.inline",
  changeSignature: "settings.languages.capability.changeSignature",
  safeDelete: "settings.languages.capability.safeDelete",
  moveMembers: "settings.languages.capability.moveMembers",
  quickFix: "settings.languages.capability.quickFix",
  diagnostics: "settings.languages.capability.diagnostics",
} as const;

/** What languages call themselves; others are shown by their id. */
const LANGUAGE_NAMES: Record<string, string> = {
  cpp: "C/C++",
  csharp: "C#",
  css: "CSS",
  dockerfile: "Dockerfile",
  dotenv: ".env",
  go: "Go",
  graphql: "GraphQL",
  helm: "Helm",
  html: "HTML",
  http: "HTTP",
  java: "Java",
  javascript: "JavaScript",
  json: "JSON",
  kotlin: "Kotlin",
  lua: "Lua",
  markdown: "Markdown",
  nginx: "Nginx",
  php: "PHP",
  properties: "Properties",
  protobuf: "Protobuf",
  python: "Python",
  ruby: "Ruby",
  rust: "Rust",
  shell: "Shell",
  sql: "SQL",
  terraform: "Terraform",
  toml: "TOML",
  typescript: "TypeScript",
  vue: "Vue",
  xml: "XML",
  yaml: "YAML",
};

export function CapabilityRoutes({ value, disabled, onChange }: { value: unknown; disabled: boolean; onChange: (value: unknown) => void }) {
  const { t } = useTranslation();
  const [languages, setLanguages] = useState<Language[] | null>(null);
  const [failure, setFailure] = useState<string | null>(null);
  const [current, setCurrent] = useState("");
  /** Whether languages with a single provider are listed too. */
  const [all, setAll] = useState(false);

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
        if (live) setFailure(errorText(reason));
      }
    })();
    return () => {
      live = false;
    };
    // The choices shown come from `value`; the providers only change with plugins.
  }, []);

  if (failure !== null) return <p role="alert" className="w-80 text-xs text-danger">{failure}</p>;
  if (!languages) return <Loading className="min-w-0 flex-1" />;
  const choices = value as Record<string, Record<string, string>> | null;
  const changed = (language: Language) => Object.values(choices?.[language.id] ?? {}).some((choice) => choice !== "auto");
  const languageName = (id: string) => (id === "text" ? t("settings.languages.text") : (LANGUAGE_NAMES[id] ?? id));
  // What nobody provides has nothing to choose.
  const provided = languages
    .map(({ id, capabilities }) => ({ id, capabilities: capabilities.filter(({ providers }) => providers.length > 0) }))
    .filter(({ capabilities }) => capabilities.length > 0)
    .sort((a, b) => languageName(a.id).localeCompare(languageName(b.id)));
  const several = provided.filter((language) => changed(language) || language.capabilities.some(({ providers }) => providers.length > 1));
  const shown = all ? provided : several;
  const language = shown.find(({ id }) => id === current) ?? shown[0];
  // The plugin's name is enough unless it provides the language in several ways.
  const ways = new Map<string, Set<string>>();
  for (const { plugin, id } of language?.capabilities.flatMap(({ providers }) => providers) ?? []) ways.set(plugin, (ways.get(plugin) ?? new Set()).add(id));
  const providerName = ({ plugin, name, server }: Provider) => ((ways.get(plugin)?.size ?? 0) > 1 ? `${pluginText(plugin, name)} · ${server}` : pluginText(plugin, name));
  const names = language ? [...new Set(language.capabilities.flatMap(({ providers }) => providers.map(providerName)))] : [];
  return (
    <div className="flex min-w-0 flex-1 flex-col gap-3">
      {provided.length > several.length && (
        <label className="flex items-center gap-2 text-xs text-fg-muted">
          <Switch checked={all} onCheckedChange={setAll} aria-label={t("settings.languages.all")} />
          {t("settings.languages.all")}
        </label>
      )}
      {!language ? (
        <p className="text-xs text-fg-muted">{t("settings.languages.noServers")}</p>
      ) : (
        <Tabs
          value={language.id}
          onValueChange={setCurrent}
          aria-label={t("settings.languages.routes")}
          items={shown.map((one) => ({
            value: one.id,
            label: (
              <>
                {languageName(one.id)}
                {changed(one) && <span aria-label={t("settings.modified")} className="size-1.5 rounded-full bg-primary" />}
              </>
            ),
          }))}
        >
          <div className="flex flex-col gap-1.5 px-1 pt-3">
            <p className="pb-1 text-xs text-fg">{t("settings.languages.providers", { language: languageName(language.id), names: names.join(", ") })}</p>
            {language.capabilities.map((capability) => {
              const chosen = choices?.[language.id]?.[capability.id] ?? "auto";
              const title = capability.id in CAPABILITY_TITLES ? t(CAPABILITY_TITLES[capability.id as keyof typeof CAPABILITY_TITLES]) : capability.id;
              const first = capability.providers[0];
              const options = [
                { value: "auto", label: first ? t("settings.languages.autoFirst", { name: providerName(first) }) : t("settings.languages.auto") },
                ...capability.providers.map((provider) => ({ value: provider.id, label: providerName(provider) })),
                { value: "off", label: t("settings.languages.off") },
              ];
              return (
                <div key={capability.id} className="flex items-center justify-between gap-4">
                  <span className="shrink-0 text-xs text-fg-muted">{title}</span>
                  <Select
                    aria-label={title}
                    value={options.some((option) => option.value === chosen) ? chosen : "auto"}
                    disabled={disabled}
                    onValueChange={(choice: string) => onChange(withChoice(value, language.id, capability.id, choice))}
                    options={options}
                    className="w-96"
                  />
                </div>
              );
            })}
          </div>
        </Tabs>
      )}
    </div>
  );
}
