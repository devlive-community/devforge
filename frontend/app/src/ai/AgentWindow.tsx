// The Agent tool window: which agent works, the IDE's own or one installed on this computer, and
// what goes on with it.

import { IconButton, Select } from "@devforge/ui";
import { Settings } from "lucide-react";
import { useEffect } from "react";
import { useTranslation } from "react-i18next";

import { openSettings, saveSetting, useSettings } from "../settings/store.ts";
import { AgentPanel } from "./AgentPanel.tsx";
import { loadAcp, useAcp } from "./acpStore.ts";
import { ExternalAgentPanel } from "./ExternalAgentPanel.tsx";
import { useHandover } from "./handover.ts";

const AGENT = "ai.agent";
/** The IDE's own in the list, which takes no empty value. */
const OWN = "\u0000own";

export function AgentWindow() {
  const { t } = useTranslation();
  const agents = useAcp((state) => state.agents);
  const chosen = useSettings((state) => state.values[AGENT]);
  const handed = useHandover((state) => state.waiting.length > 0);
  // Looked for again when a path in the settings changes.
  const programs = useSettings((state) => ["claudeProgram", "codexProgram", "opencodeProgram", "externalAgents"].map((key) => JSON.stringify(state.values[`ai.${key}`])).join());
  useEffect(() => {
    void loadAcp();
  }, [programs]);
  const choose = (id: string) => {
    const value = id === OWN ? "" : id;
    // At once: what is typed next is for the one chosen.
    useSettings.setState((state) => ({ values: { ...state.values, [AGENT]: value } }));
    void saveSetting(AGENT, value);
  };
  // What is handed over from elsewhere is for the IDE's own.
  useEffect(() => {
    if (handed && chosen) choose(OWN);
  }, [handed, chosen]);
  const agent = agents.find((one) => one.id === chosen);
  return (
    <div className="flex min-h-0 flex-1 flex-col">
      {agents.length > 0 && (
        <div className="flex shrink-0 items-center gap-1 border-b border-border px-2 py-1">
          <Select
            size="sm"
            className="min-w-0 flex-1"
            aria-label={t("ai.acp.agent")}
            value={agent?.id ?? OWN}
            onValueChange={choose}
            options={[{ value: OWN, label: t("ai.acp.own") }, ...agents.map(({ id, name }) => ({ value: id, label: name }))]}
          />
          <IconButton size="sm" label={t("ai.acp.settings")} icon={<Settings size={14} />} onClick={() => openSettings("ai#tools")} />
        </div>
      )}
      {agent ? <ExternalAgentPanel key={agent.id} agent={agent} /> : <AgentPanel />}
    </div>
  );
}
