// How many tokens of context the agent gives a model: what its service says, or what the user
// knows better. The value is `{"<provider> <model>": tokens}`.

import { Button, Input, Select } from "@devforge/ui";
import { useState } from "react";
import { useTranslation } from "react-i18next";

import { keyOf } from "../ai/agentRoutes.ts";
import { contextSizesOf, tokensOf } from "./schema.ts";
import { useModels } from "./useModels.tsx";

export function ContextSizes({ value, disabled, onChange }: { value: unknown; disabled: boolean; onChange: (value: unknown) => void }) {
  const { t, i18n } = useTranslation();
  const sizes = contextSizesOf(value);
  const { routes, options, problem } = useModels((first) => {
    setChosen(first);
    setText(String(contextSizesOf(value)[first] ?? ""));
  });
  const [chosen, setChosen] = useState("");
  const [text, setText] = useState("");

  if (!routes || problem) return problem;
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
