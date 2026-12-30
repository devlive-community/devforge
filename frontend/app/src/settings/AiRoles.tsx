// The model of each AI role: a provider an installed plugin offers (`ai/providers`), one of its
// models (`ai/models`) and, where the model has them, an effort. The value is
// `{<role>: {provider, model, effort?}}`.

import { Select, toast } from "@devforge/ui";
import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";

import { Loading } from "../chrome/Loading.tsx";
import { core } from "../dfp.ts";
import { errorText } from "../errors.ts";
import { loadNamespaces, pluginText } from "../i18n.ts";
import { withRole, type AiRoute } from "./schema.ts";

interface Model {
  id: string;
  title?: string | null;
  efforts?: string[];
}

interface Provider {
  id: string;
  plugin: string;
  title: string;
}

const ROLES = ["chat", "agent", "subagent", "edit", "completion", "commit"] as const;
const NONE = "";

export function AiRoles({ value, disabled, onChange }: { value: unknown; disabled: boolean; onChange: (value: unknown) => void }) {
  const { t, i18n } = useTranslation();
  const [providers, setProviders] = useState<Provider[] | null>(null);
  const [failure, setFailure] = useState<string | null>(null);
  const [models, setModels] = useState<Record<string, Model[]>>({});
  // A provider chosen before its model, by role.
  const [pending, setPending] = useState<Record<string, string>>({});
  const roles = (value ?? {}) as Record<string, AiRoute>;

  const loadModels = async (provider: string) => {
    if (!provider || models[provider]) return;
    const client = await core();
    if (!client) return;
    try {
      const found = await client.request<Model[]>("ai/models", { provider });
      setModels((before) => ({ ...before, [provider]: found }));
    } catch (reason) {
      toast({ title: errorText(reason), tone: "danger" });
      setModels((before) => ({ ...before, [provider]: [] }));
    }
  };

  useEffect(() => {
    let live = true;
    void (async () => {
      const client = await core();
      if (!client) return;
      try {
        const found = await client.request<Provider[]>("ai/providers");
        await loadNamespaces(client, [...new Set(found.map((p) => p.plugin))]);
        if (live) setProviders(found);
      } catch (reason) {
        if (live) setFailure(errorText(reason));
      }
    })();
    return () => {
      live = false;
    };
  }, []);
  useEffect(() => {
    for (const route of Object.values(roles)) void loadModels(route.provider);
    // Models are asked for once per provider shown.
  }, [value]);

  if (failure !== null) return <p role="alert" className="w-80 text-xs text-danger">{failure}</p>;
  if (!providers) return <Loading className="w-80" />;
  if (providers.length === 0) return <p className="w-80 text-xs text-fg-muted">{t("settings.ai.noProviders")}</p>;

  const chooseProvider = (role: string, chosen: string) => {
    setPending((before) => {
      const next = { ...before };
      if (chosen) next[role] = chosen;
      else delete next[role];
      return next;
    });
    if (chosen) void loadModels(chosen);
    if (roles[role] && roles[role].provider !== chosen) onChange(withRole(value, role, null));
  };

  return (
    <div className="flex w-[26rem] flex-col gap-2">
      {ROLES.map((role) => {
        const route = roles[role];
        const provider = route?.provider ?? pending[role] ?? NONE;
        const listed = models[provider] ?? [];
        const model = listed.find((m) => m.id === route?.model);
        const plugin = providers.find((p) => p.id === provider)?.plugin;
        // A model's title is a text of the plugin that offers it.
        const modelOptions = listed.map((m) => ({ value: m.id, label: m.title && plugin ? pluginText(plugin, m.title) : m.title || m.id }));
        if (route && !model) modelOptions.unshift({ value: route.model, label: route.model });
        const efforts = model?.efforts ?? [];
        return (
          <div key={role} className="grid grid-cols-[5.5rem_1fr_1fr_6rem] items-center gap-1.5">
            <span className="text-xs text-fg-muted">{t(`settings.ai.role.${role}`)}</span>
            <Select
              size="sm"
              value={provider}
              disabled={disabled}
              onValueChange={(chosen: string) => chooseProvider(role, chosen)}
              options={[{ value: NONE, label: t(role === "subagent" ? "settings.ai.asAgent" : "settings.ai.none") }, ...providers.map((p) => ({ value: p.id, label: pluginText(p.plugin, p.title) }))]}
            />
            <Select
              size="sm"
              value={route?.model ?? null}
              placeholder={t("settings.ai.model")}
              disabled={disabled || !provider}
              onValueChange={(chosen: string) => onChange(withRole(value, role, { provider, model: chosen }))}
              options={modelOptions}
            />
            <Select
              size="sm"
              value={route?.effort ?? NONE}
              disabled={disabled || !route || efforts.length === 0}
              onValueChange={(effort: string) => route && onChange(withRole(value, role, { ...route, effort }))}
              options={[{ value: NONE, label: t("settings.ai.effortDefault") }, ...efforts.map((e) => ({ value: e, label: i18n.exists(`settings.ai.efforts.${e}`) ? t(`settings.ai.efforts.${e}` as never) : e }))]}
            />
          </div>
        );
      })}
    </div>
  );
}
