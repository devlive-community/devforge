import { PluginErrorBoundary, loadModule, type ModuleError, type PluginUiSdk, type PtyApi, type PtyInfo } from "@devforge/plugin-ui";
import type { RequestOptions } from "@devforge/protocol";
import * as ui from "@devforge/ui";
import { Spinner } from "@devforge/ui";
import * as React from "react";
import { useEffect, useState, type ComponentType } from "react";
import { useTranslation } from "react-i18next";

import { boot } from "../boot.ts";
import { core } from "../dfp.ts";
import i18n, { pluginText } from "../i18n.ts";
import type { ToolWindow } from "./types.ts";

/** Where the page loads a plugin's file from (crates/app/devforge-desktop/src/plugin_files.rs). */
export function pluginFileUrl(plugin: string, path: string, version: string): string {
  const base = boot().os === "windows" ? "http://devforge-plugin.localhost" : "devforge-plugin://localhost";
  const encoded = path.split("/").map(encodeURIComponent).join("/");
  return `${base}/${encodeURIComponent(plugin)}/${encoded}?v=${encodeURIComponent(version)}`;
}

async function call<T>(method: string, params: unknown, options?: RequestOptions): Promise<T> {
  const client = await core();
  if (!client) throw new Error("no core");
  return client.request<T>(method, params, options);
}

/** Pseudo terminals for `plugin`; the core checks its permission on every call. */
function ptyFor(plugin: string): PtyApi {
  return {
    create: (options = {}) => call<PtyInfo>("pty/create", { plugin, ...options }),
    list: () => call<PtyInfo[]>("pty/list", { plugin }),
    write: async (id, data) => void (await call("pty/write", { plugin, id, data })),
    resize: async (id, cols, rows) => void (await call("pty/resize", { plugin, id, cols, rows })),
    close: async (id) => void (await call("pty/close", { plugin, id })),
    attach: async (id, onData, signal) => {
      const done = await call<{ exitCode: number | null } | null>(
        "pty/attach",
        { plugin, id },
        signal ? { signal, onBytes: onData } : { onBytes: onData },
      );
      return done?.exitCode ?? null;
    },
  };
}

function sdkFor(plugin: string): PluginUiSdk {
  return {
    apiVersion: 1,
    plugin,
    React,
    ui: { ...ui },
    t: (key, values) => (values ? String(i18n.t(key as never, { ns: plugin, ...values } as never)) : pluginText(plugin, key)),
    run: (command, args) => call("commands/run", { command, args: args ?? null }),
    pty: ptyFor(plugin),
  };
}

/** Words a module failure: the host's own codes, or what the plugin's code threw. */
function describe(error: unknown): string {
  const code = (error as Partial<ModuleError> | null)?.code;
  if (typeof code === "string" && code.startsWith("plugin.ui-module.")) {
    return String(i18n.t(`errors.${code}` as never));
  }
  return i18n.t("errors.plugin.ui-module.crashed");
}

/** A plugin's own component in tool window `window`, behind an error boundary. */
export function PluginModule({ window }: { window: ToolWindow }) {
  const { t } = useTranslation();
  const [state, setState] = useState<{ component: ComponentType | null; error: unknown }>({ component: null, error: null });
  const [attempt, setAttempt] = useState(0);

  useEffect(() => {
    if (!window.module) return;
    let live = true;
    setState({ component: null, error: null });
    loadModule(pluginFileUrl(window.plugin, window.module, `${window.version}-${attempt}`), sdkFor(window.plugin)).then(
      (component) => live && setState({ component, error: null }),
      (error: unknown) => {
        console.warn("a plugin UI module failed to load", window.plugin, error);
        if (live) setState({ component: null, error });
      },
    );
    return () => {
      live = false;
    };
  }, [window.plugin, window.module, window.version, attempt]);

  const retry = () => setAttempt((n) => n + 1);
  const Loaded = state.component;
  return (
    <PluginErrorBoundary
      key={attempt}
      describe={describe}
      retryLabel={t("view.retry")}
      onRetry={retry}
      onError={(error) => console.warn("a plugin UI module crashed", window.plugin, error)}
    >
      {state.error ? (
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
        <Loaded />
      ) : (
        <div className="flex flex-1 items-center justify-center">
          <Spinner className="size-4" />
        </div>
      )}
    </PluginErrorBoundary>
  );
}
