// What a million tokens of a model cost, which services do not tell: with it, sessions show about
// what they cost. The value is `{"<provider> <model>": {input, cached?, output, currency?}}`.

import { Button, Input, Select } from "@devforge/ui";
import { useState } from "react";
import { useTranslation } from "react-i18next";

import { amountOf, pricesOf } from "../ai/prices.ts";
import { useModels } from "./useModels.tsx";

const FIELDS = ["currency", "input", "cached", "output"] as const;
type Typed = Record<(typeof FIELDS)[number], string>;

export function ModelPrices({ value, disabled, onChange }: { value: unknown; disabled: boolean; onChange: (value: unknown) => void }) {
  const { t } = useTranslation();
  const prices = pricesOf(value);
  const typedFor = (key: string): Typed => {
    const price = prices[key];
    // Mostly all of them are paid in the same currency.
    const currency = price ? price.currency : Object.values(prices)[0]?.currency;
    return { currency: currency ?? "", input: String(price?.input ?? ""), cached: String(price?.cached ?? ""), output: String(price?.output ?? "") };
  };
  const [chosen, setChosen] = useState("");
  const [typed, setTyped] = useState<Typed>({ currency: "", input: "", cached: "", output: "" });
  const choose = (key: string) => {
    setChosen(key);
    setTyped(typedFor(key));
  };
  const { options, problem } = useModels(choose);
  if (problem) return problem;

  const [input, cached, output] = [amountOf(typed.input), amountOf(typed.cached), amountOf(typed.output)];
  const wrong = [input, cached, output].includes(null);
  const empty = input === undefined && cached === undefined && output === undefined;
  const whole = typeof input === "number" && typeof output === "number";
  const before = typedFor(chosen);
  const same = FIELDS.every((field) => typed[field].trim() === before[field]);
  const save = () => {
    const { [chosen]: _, ...rest } = prices;
    const currency = typed.currency.trim();
    onChange(whole ? { ...rest, [chosen]: { input, output, ...(typeof cached === "number" ? { cached } : {}), ...(currency ? { currency } : {}) } } : rest);
  };
  return (
    <div className="flex w-[26rem] flex-col gap-2">
      <Select size="sm" disabled={disabled} aria-label={t("settings.ai.model")} value={chosen} onValueChange={choose} options={options} />
      <div className="flex items-end gap-2">
        {FIELDS.map((field) => (
          <label key={field} className="flex min-w-0 flex-1 flex-col gap-1 text-xs text-fg-muted">
            {t(`settings.ai.price.${field}`)}
            <Input
              size="sm"
              disabled={disabled}
              maxLength={field === "currency" ? 8 : 16}
              aria-invalid={field !== "currency" && amountOf(typed[field]) === null}
              value={typed[field]}
              onValueChange={(text: string) => setTyped((now) => ({ ...now, [field]: text }))}
            />
          </label>
        ))}
        <Button size="sm" variant="primary" disabled={disabled || wrong || same || !(whole || empty)} onClick={save}>
          {t("settings.templates.save")}
        </Button>
      </div>
      {wrong ? <p className="text-xs text-danger">{t("settings.ai.price.invalid")}</p> : null}
    </div>
  );
}
