import { Empty, IconButton } from "@devforge/ui";
import { Minus, PanelTop } from "lucide-react";
import { useTranslation } from "react-i18next";

import { pluginText } from "../i18n.ts";
import { PluginModule } from "./PluginModule.tsx";
import { PluginView } from "./PluginView.tsx";
import { PluginWebview } from "./PluginWebview.tsx";
import { AgentPanel } from "../ai/AgentPanel.tsx";
import { ChatPanel } from "../ai/ChatPanel.tsx";
import { ExternalAgentPanel } from "../ai/ExternalAgentPanel.tsx";
import { DebugPanel } from "../debug/DebugPanel.tsx";
import { ProblemsPanel } from "../problems/ProblemsPanel.tsx";
import { RunConsole } from "../run/RunConsole.tsx";
import { TodoPanel } from "../todo/TodoPanel.tsx";
import type { ToolWindow } from "./types.ts";

/** An open tool window: its title bar and its view. */
export function ToolWindowPanel({ window, onHide }: { window: ToolWindow; onHide(): void }) {
  const { t } = useTranslation();
  const title = pluginText(window.plugin, window.title);
  return (
    <section aria-label={title} className="flex h-full min-h-0 min-w-0 flex-col bg-surface">
      <header className="flex h-8 shrink-0 items-center gap-2 pr-1 pl-3">
        <h2 className="min-w-0 flex-1 truncate text-[13px] font-medium text-fg">{title}</h2>
        <IconButton size="sm" label={t("workbench.hide")} icon={<Minus size={14} />} onClick={onHide} />
      </header>
      {window.builtin === "run" ? (
        <RunConsole />
      ) : window.builtin === "debug" ? (
        <DebugPanel />
      ) : window.builtin === "problems" ? (
        <ProblemsPanel />
      ) : window.builtin === "todo" ? (
        <TodoPanel />
      ) : window.builtin === "aiChat" ? (
        <ChatPanel />
      ) : window.builtin === "aiAgent" ? (
        <AgentPanel />
      ) : window.builtin === "aiExternalAgent" ? (
        <ExternalAgentPanel />
      ) : window.webview ? (
        <div className="flex min-h-0 flex-1 flex-col">
          <PluginWebview window={window} />
        </div>
      ) : window.module ? (
        <div className="flex min-h-0 flex-1 flex-col">
          <PluginModule plugin={window.plugin} module={window.module} version={window.version} />
        </div>
      ) : window.hasView ? (
        <div className="flex min-h-0 flex-1 flex-col">
          <PluginView window={window.id} />
        </div>
      ) : (
        <div className="flex min-h-0 flex-1 items-center justify-center">
          <Empty icon={<PanelTop size={24} strokeWidth={1.5} />} title={t("workbench.noView")} />
        </div>
      )}
    </section>
  );
}
