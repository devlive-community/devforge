// How many tokens of context the agent gives a model: what its service says, or what the user
// knows better. The value is `{"<provider> <model>": tokens}`.

import { Button, Input, Select, Spinner } from "@devforge/ui";
import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";

import { keyOf, optionsOf, type Routes } from "../ai/agentRoutes.ts";
import { call, workspace } from "../ai/store.ts";
import { core } from "../dfp.ts";
import { errorText } from "../errors.ts";
import { loadNamespaces, pluginText } from "../i18n.ts";
import { contextSizesOf, tokensOf } from "./schema.ts";

export function ContextSizes({ value, disabled, onChange }: { value: unknown; disabled: boolean; onChange: (value: unknown) => void }) {
  const { t, i18n } = useTranslation();
  const sizes = contextSizesOf(value);
  const [routes, setRoutes] = useState<Routes | null>(null);
  const [failed, setFailed] = useState<string | null>(null);
  const [chosen, setChosen] = useState("");
  const [text, setText] = useState("");

  useEffect(() => {
    let live = true;
    void call<Routes>("aiAgent/routes", { workspace: workspace() })
      .then(async (found) => {
        const client = await core();
        if (client) await loadNamespaces(client, [...new Set(found.providers.map((provider) => provider.plugin))]);
        if (!live) return;
        const first = keyOf(found.default) || (optionsOf(found, null, pluginText)[0]?.value ?? "");
        setRoutes(found);
        setChosen(first);
        setText(String(contextSizesOf(value)[first] ?? ""));
      })
      .catch((reason: unknown) => live && setFailed(errorText(reason)));
    return () => {
      live = false;
    };
    // The models are asked for once, as the page opens.
  }, []);

  if (failed) return <p className="text-xs text-danger">{failed}</p>;
  if (!routes)
    return (
      <div className="flex h-16 w-[26rem] items-center justify-center">
        <Spinner />
      </div>
    );
  const options = optionsOf(routes, routes.default, pluginText);
  if (!options.length) return <p className="text-xs text-fg-muted">{t("settings.ai.noProviders")}</p>;
  const own = routes.providers.flatMap((provider) => provider.models.map((model) => ({ key: keyOf({ provider: provider.id, model: model.id }), context: model.context })));
  const known = own.find((model) => model.key === chosen)?.context;
  const typed = text.trim() ? tokensOf(text) : undefined;
  const save = () => {
    const { [chosen]: _, ...rest } = sizes;
    onChange(typed ? { ...rest, [chosen]: typed } : rest);
  };
  return (
    <div className="flex w-[26rem] flex-col gap-2">
      <Select
        size="sm"
        disabled={disabled}
        aria-label={t("settings.ai.model")}
        value={chosen}
        onValueChange={(key: string) => {
          setChosen(key);
          setText(String(sizes[key] ?? ""));
        }}
        options={options}
      />
      <div className="flex gap-2">
        <Input
          size="sm"
          disabled={disabled}
          aria-label={t("settings.ai.contextSizes")}
          aria-invalid={typed === null}
          placeholder={known ? t("settings.ai.contextKnown", { count: known.toLocaleString(i18n.language) }) : t("settings.ai.contextUnknown")}
          value={text}
          onValueChange={setText}
        />
        <Button size="sm" variant="primary" disabled={disabled || typed === null || typed === sizes[chosen]} onClick={save}>
          {t("settings.templates.save")}
        </Button>
      </div>
      {typed === null ? <p className="text-xs text-danger">{t("settings.ai.contextInvalid")}</p> : null}
    </div>
  );
}
