import { PluginErrorBoundary, loadModule, type ModuleError, type BackendApi, type PluginUiSdk } from "@devforge/plugin-ui";
import { RequestFailed } from "@devforge/protocol";
import * as ui from "@devforge/ui";
import { Spinner } from "@devforge/ui";
import * as React from "react";
import { useEffect, useState, type ComponentType, type ReactNode } from "react";
import { useTranslation } from "react-i18next";

import { boot } from "../boot.ts";
import { showDiff } from "../diff/store.ts";
import { activeTab, type EditorLayout } from "../editor/layout.ts";
import { openFile, sendTyping, useEditor } from "../editor/store.ts";
import { showMerge } from "../merge/store.ts";
import { refactor } from "../refactor/store.ts";
import { linksIn } from "../run/linkStore.ts";
import { core } from "../dfp.ts";
import i18n, { hasPluginText, pluginText } from "../i18n.ts";
import { handOver } from "../ai/handover.ts";
import { Markdown } from "../ai/Markdown.tsx";
import { ConsoleOutput } from "../run/ConsoleText.tsx";
import { openSettings } from "../settings/store.ts";
import { CodeField } from "./CodeField.tsx";
import { openToolWindow } from "./openToolWindow.ts";
import { deliverPluginCommand, onPluginCommand } from "./pluginCommands.ts";

/** Where the page loads a plugin's file from (crates/app/devforge-desktop/src/plugin_files.rs). */
export function pluginFileUrl(plugin: string, path: string, version: string): string {
  const base = boot().os === "windows" ? "http://devforge-plugin.localhost" : "devforge-plugin://localhost";
  const encoded = path.split("/").map(encodeURIComponent).join("/");
  return `${base}/${encodeURIComponent(plugin)}/${encoded}?v=${encodeURIComponent(version)}`;
}

async function call<T>(method: string, params: unknown): Promise<T> {
  const client = await core();
  if (!client) throw new RequestFailed({ code: "protocol.transport.closed" });
  return client.request<T>(method, params);
}

/** `plugin`'s own code (crates/app/devforge-desktop/src/backends.rs). */
function backendFor(plugin: string): BackendApi {
  return {
    call: <T,>(method: string, params?: unknown) => call<T>("pluginBackend/call", { plugin, method, params: params ?? null }),
    on: (topic, handler) => {
      let stop: (() => void) | null = null;
      let stopped = false;
      void core()?.then((client) => {
        if (!client || stopped) return;
        stop = client.subscribe("pluginBackend/event", (params) => {
          const event = params as { plugin?: string; topic?: string; data?: unknown } | null;
          if (event?.plugin === plugin && event.topic === topic) handler(event.data);
        });
      });
      return () => {
        stopped = true;
        stop?.();
      };
    },
  };
}

/** Opens the settings at `plugin`'s page `page`; another plugin's is not opened. */
async function showPage(plugin: string, page: string, part: string | null): Promise<void> {
  const pages = await call<{ id: string; plugin: string }[]>("settings/pages", null).catch(() => []);
  if (pages.some((one) => one.plugin === plugin && one.id === page)) openSettings(page, part);
}

export function sdkFor(plugin: string): PluginUiSdk {
  return {
    apiVersion: 1,
    plugin,
    React,
    ui: { ...ui, CodeField, ConsoleText: ConsoleOutput, Markdown },
    t: (key, values) => pluginTextOrPlatform(plugin, key, values ?? {}),
    run: async (command, args) => {
      try {
        return await call("commands/run", { command, args: args ?? null });
      } catch (error) {
        // One of the plugin's own that no code registered is for its modules, as from a menu.
        if (!command.startsWith(`${plugin}.`) || (error as { code?: string } | null)?.code !== "command.not-found") throw error;
        deliverPluginCommand(plugin, command, args ?? null);
        return null;
      }
    },
    backend: backendFor(plugin),
    showDiff,
    showMerge,
    openFile: (path, at) => void openFile(path, at ? { reveal: { line: at.line, from: at.from, to: at.to } } : {}),
    openToolWindow: (id) => openToolWindow((window) => window.id === id),
    openSettings: (page, part) => void showPage(plugin, page, part ?? null),
    openProject: (path) => call("project/open", { path }).then(() => undefined),
    openUrl: (url) => call("shell/openUrl", { url }).then(() => undefined),
    linksIn,
    applyChanges: (set) => refactor(set, plugin, false, "change"),
    pickFile: () => call<{ path: string | null }>("shell/pickFile", null).then((answer) => answer.path),
    pickFolder: () => call<{ path: string | null }>("shell/pickFolder", null).then((answer) => answer.path),
    saveFile: (name) => call<{ path: string | null }>("shell/saveFile", { name }).then((answer) => answer.path),
    saveText: (name, text) => call<{ path: string | null }>("shell/saveText", { name, text }).then((answer) => answer.path),
    saveFiles: async () => {
      await sendTyping();
      await call("commands/run", { command: "platform.file.saveAll", args: null });
    },
    activeFile: () => activeFile(useEditor.getState().layout),
    ai: {
      commitMessage: (diff, root) =>
        call<{ message: string }>("aiEdit/commitMessage", { id: `commit-${Date.now()}`, workspace: root ?? null, diff }).then(
          (answer) => answer.message,
        ),
      toAgent: handOver,
    },
    onCommand: (command, handler) => (command.startsWith(`${plugin}.`) ? onPluginCommand(command, handler) : () => {}),
    onActiveFile: (listener) =>
      useEditor.subscribe((state, previous) => {
        const now = activeFile(state.layout);
        if (now !== activeFile(previous.layout)) listener(now);
      }),
  };
}

/** The file of the editor the user works in, if any. */
/**
 * A text of `plugin`; for an error it has no words of its own (`error.<code>`), the platform's
 * (`errors.<code>`): a plugin's call fails with the platform's codes too.
 */
function pluginTextOrPlatform(plugin: string, key: string, values: Record<string, unknown>): string {
  if (key.startsWith("error.") && !hasPluginText(plugin, key) && i18n.exists(`errors.${key.slice(6)}`)) {
    return String(i18n.t(`errors.${key.slice(6)}` as never, values as never));
  }
  return pluginText(plugin, key, values);
}

function activeFile(layout: EditorLayout): string | null {
  return activeTab(layout)?.document.path ?? null;
}

/** Words a module failure: the host's own codes, or what the plugin's code threw. */
function describe(error: unknown): string {
  const code = (error as Partial<ModuleError> | null)?.code;
  if (typeof code === "string" && code.startsWith("plugin.ui-module.")) {
    return String(i18n.t(`errors.${code}` as never));
  }
  return i18n.t("errors.plugin.ui-module.crashed");
}

/** Which module of which plugin to mount. */
export interface ModuleRef {
  plugin: string;
  /** Its path in the plugin's package, under `ui/`. */
  module: string;
  /** The plugin's version, so a new one is loaded afresh. */
  version: string;
}

/** What shows instead of a module while it loads or when it failed, for small places. */
export interface ModuleFallback {
  fallback?: ReactNode;
  /** What the component is given; the same object while nothing in it changed. */
  given?: Record<string, unknown>;
}

/** A plugin's own component (a tool window, a settings page), behind an error boundary. */
export function PluginModule({ plugin, module, version, fallback, given }: ModuleRef & ModuleFallback) {
  const { t } = useTranslation();
  const [state, setState] = useState<{ component: ComponentType<Record<string, unknown>> | null; error: unknown }>({ component: null, error: null });
  const [attempt, setAttempt] = useState(0);

  useEffect(() => {
    let live = true;
    setState({ component: null, error: null });
    loadModule(pluginFileUrl(plugin, module, `${version}-${attempt}`), sdkFor(plugin)).then(
      (component) => live && setState({ component: component as ComponentType<Record<string, unknown>>, error: null }),
      (error: unknown) => {
        console.warn("a plugin UI module failed to load", plugin, error);
        if (live) setState({ component: null, error });
      },
    );
    return () => {
      live = false;
    };
  }, [plugin, module, version, attempt]);

  const retry = () => setAttempt((n) => n + 1);
  const Loaded = state.component;
  return (
    <PluginErrorBoundary
      key={attempt}
      describe={describe}
      retryLabel={t("view.retry")}
      onRetry={retry}
      onError={(error) => console.warn("a plugin UI module crashed", plugin, error)}
    >
      {fallback !== undefined && !Loaded ? (
        fallback
      ) : state.error ? (
        <ui.Empty
          className="flex-1"
          title={describe(state.error)}
          action={
            <ui.Button size="sm" onClick={retry}>
              {t("view.retry")}
            </ui.Button>
          }
        />
      ) : Loaded ? (
        <Loaded {...given} />
      ) : (
        <div className="flex flex-1 items-center justify-center">
          <Spinner className="size-4" />
        </div>
      )}
    </PluginErrorBoundary>
  );
}
