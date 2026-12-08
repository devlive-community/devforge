import { WebviewBridge, themeVariables } from "@devforge/plugin-ui";
import { useEffect, useRef } from "react";

import { core } from "../dfp.ts";
import i18n, { pluginText } from "../i18n.ts";
import { pluginFileUrl } from "./PluginModule.tsx";
import type { ToolWindow } from "./types.ts";

/**
 * A plugin's page in a sandboxed frame: scripts run, but with no origin of their own, so the
 * page reaches neither this page nor the core except through the bridge (webview.ts).
 */
export function PluginWebview({ window: toolWindow }: { window: ToolWindow }) {
  const frame = useRef<HTMLIFrameElement>(null);
  const page = toolWindow.webview;

  useEffect(() => {
    const element = frame.current;
    if (!element || !page) return;
    const root = document.documentElement;
    const bridge = new WebviewBridge({
      // A sandboxed frame has an opaque origin, so messages to it cannot name one.
      post: (message) => element.contentWindow?.postMessage(message, "*"),
      run: async (command, args) => {
        const client = await core();
        if (!client) throw new Error("no core");
        return client.request("commands/run", { command, args, plugin: toolWindow.plugin });
      },
      onReady: () => {
        sendTheme();
        bridge.locale(i18n.language);
      },
    });
    const sendTheme = () => bridge.theme(root.classList.contains("dark"), themeVariables(getComputedStyle(root)));

    const onMessage = (event: MessageEvent) => {
      // Only this frame speaks for this plugin.
      if (event.source === element.contentWindow) bridge.handle(event.data);
    };
    window.addEventListener("message", onMessage);
    const themeWatch = new MutationObserver(sendTheme);
    // A theme switches the dark class and sets its colors on the root.
    themeWatch.observe(root, { attributes: true, attributeFilter: ["class", "style"] });
    const onLanguage = (language: string) => bridge.locale(language);
    i18n.on("languageChanged", onLanguage);
    return () => {
      window.removeEventListener("message", onMessage);
      themeWatch.disconnect();
      i18n.off("languageChanged", onLanguage);
    };
  }, [toolWindow.plugin, page]);

  if (!page) return null;
  return (
    <iframe
      ref={frame}
      title={pluginText(toolWindow.plugin, toolWindow.title)}
      src={pluginFileUrl(toolWindow.plugin, page, toolWindow.version)}
      sandbox="allow-scripts"
      referrerPolicy="no-referrer"
      className="min-h-0 w-full flex-1 border-0 bg-surface"
    />
  );
}
