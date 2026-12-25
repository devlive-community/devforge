// Which model the session shown works with from its next task on, and how hard it thinks.

import { Select } from "@devforge/ui";
import { useTranslation } from "react-i18next";

import { pluginText } from "../i18n.ts";
import { effortsOf, keyOf, optionsOf, routeOf } from "./agentRoutes.ts";
import { useAgent } from "./agentStore.ts";

const NONE = "";

export function ModelChoice({ disabled }: { disabled: boolean }) {
  const { t, i18n } = useTranslation();
  const routes = useAgent((state) => state.routes);
  const route = useAgent((state) => state.route);
  const own = optionsOf(routes, routes?.default ?? null, pluginText).find((option) => option.value === keyOf(routes?.default ?? null));
  const efforts = effortsOf(routes, route);
  const named = (effort: string) => (i18n.exists(`settings.ai.efforts.${effort}`) ? t(`settings.ai.efforts.${effort}` as never) : effort);
  return (
    <div className="flex items-center gap-1.5">
      <div className="min-w-0 flex-1">
        <Select
          size="sm"
          aria-label={t("ai.agent.model.title")}
          value={keyOf(route)}
          disabled={disabled}
          onValueChange={(key: string) => useAgent.setState({ route: routeOf(key) })}
          options={[
            { value: NONE, label: own ? t("ai.agent.model.default", { model: own.label }) : t("ai.agent.model.none") },
            ...optionsOf(routes, route, pluginText),
          ]}
        />
      </div>
      {efforts.length ? (
        <div className="w-28 shrink-0">
          <Select
            size="sm"
            aria-label={t("ai.agent.model.effort")}
            value={route?.effort ?? NONE}
            disabled={disabled}
            onValueChange={(effort: string) => {
              const used = route ?? routes?.default;
              if (used) useAgent.setState({ route: { provider: used.provider, model: used.model, ...(effort ? { effort } : {}) } });
            }}
            options={[{ value: NONE, label: t("settings.ai.effortDefault") }, ...efforts.map((effort) => ({ value: effort, label: named(effort) }))]}
          />
        </div>
      ) : null}
    </div>
  );
}
