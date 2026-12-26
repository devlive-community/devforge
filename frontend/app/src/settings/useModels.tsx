// The models a setting is given for, one chosen at a time.

import { Spinner } from "@devforge/ui";
import { useEffect, useState, type ReactNode } from "react";
import { useTranslation } from "react-i18next";

import { keyOf, optionsOf, type ModelOption, type Routes } from "../ai/agentRoutes.ts";
import { call, workspace } from "../ai/store.ts";
import { core } from "../dfp.ts";
import { errorText } from "../errors.ts";
import { loadNamespaces, pluginText } from "../i18n.ts";

/** Asks for the models once, as the page opens; `onFirst` gets the one to begin with. `problem` is shown in place of the control until there are some. */
export function useModels(onFirst: (key: string) => void): { routes: Routes | null; options: ModelOption[]; problem: ReactNode } {
  const { t } = useTranslation();
  const [routes, setRoutes] = useState<Routes | null>(null);
  const [failed, setFailed] = useState<string | null>(null);
  useEffect(() => {
    let live = true;
    void call<Routes>("aiAgent/routes", { workspace: workspace() })
      .then(async (found) => {
        const client = await core();
        if (client) await loadNamespaces(client, [...new Set(found.providers.map((provider) => provider.plugin))]);
        if (!live) return;
        setRoutes(found);
        onFirst(keyOf(found.default) || (optionsOf(found, null, pluginText)[0]?.value ?? ""));
      })
      .catch((reason: unknown) => live && setFailed(errorText(reason)));
    return () => {
      live = false;
    };
  }, []);
  const options = routes ? optionsOf(routes, routes.default, pluginText) : [];
  let problem: ReactNode = null;
  if (failed) problem = <p className="text-xs text-danger">{failed}</p>;
  else if (!routes)
    problem = (
      <div className="flex h-16 w-[26rem] items-center justify-center">
        <Spinner />
      </div>
    );
  else if (!options.length) problem = <p className="text-xs text-fg-muted">{t("settings.ai.noProviders")}</p>;
  return { routes, options, problem };
}
