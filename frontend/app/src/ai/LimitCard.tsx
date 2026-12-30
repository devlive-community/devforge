import { Button } from "@devforge/ui";
import { CircleDollarSign } from "lucide-react";
import { useTranslation } from "react-i18next";

import type { CallState } from "./agentModel.ts";
import { answer } from "./agentStore.ts";
import { moneyText } from "./prices.ts";
import { limitOf } from "./spending.ts";

/** Asks whether the agent goes on though a limit the user set is reached. */
export function LimitCard({ state }: { state: CallState }) {
  const { t, i18n } = useTranslation();
  const { span, currency, spent, limit } = limitOf(state.call.input);
  const amount = (value: number) =>
    currency === null
      ? t("ai.agent.limit.tokens", { count: value })
      : moneyText(new Map([[currency, value]]), i18n.language);
  return (
    <div role="group" aria-label={t("ai.agent.limit.title")} className="flex flex-col gap-2 rounded-md border border-warning bg-bg p-2.5 text-xs">
      <p className="flex items-center gap-1.5 font-medium text-fg">
        <CircleDollarSign size={14} className="shrink-0 text-warning" />
        {t("ai.agent.limit.title")}
      </p>
      <p className="text-fg-muted">{t(`ai.agent.limit.${span}`, { spent: amount(spent), limit: amount(limit) })}</p>
      <div className="flex flex-wrap items-center gap-1.5">
        <Button size="sm" onClick={() => void answer(state.call.id, { answer: "approve" })}>
          {t("ai.agent.limit.more", { limit: amount(limit) })}
        </Button>
        <Button size="sm" variant="ghost" onClick={() => void answer(state.call.id, { answer: "deny" })}>
          {t("ai.agent.limit.stop")}
        </Button>
      </div>
    </div>
  );
}
