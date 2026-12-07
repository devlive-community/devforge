// UI modules: plugin components the host mounts in its own React tree.
//
// A module is an ES module in the plugin's `ui/` folder. Its default export receives the SDK
// and returns the component to mount:
//
//   export default function define(sdk) {
//     const { React, ui } = sdk;
//     return function Panel() {
//       return React.createElement(ui.Empty, { title: sdk.t("panel.empty") });
//     };
//   }
//
// The SDK carries the host's React and components, so a module never bundles its own and
// always matches the host's theme. Modules style themselves with those components and the
// host's design variables (`var(--df-…)` in inline styles); the host's utility classes are
// generated from its own sources only and may be missing for a module. Modules run with the page's rights: only plugins granted
// the `ui-module` permission (reviewed and signed) may ship one.

import type { ComponentType } from "react";

/** A pseudo terminal running the user's shell. */
export interface PtyInfo {
  id: number;
  /** The shell's name, e.g. `zsh`. */
  title: string;
  cwd: string;
  /** Set once the shell ended. */
  exitCode: number | null;
}

/**
 * The user's shell in pseudo terminals the platform runs, for plugins granted
 * `process = ["@shell"]`; others get `pty.not-permitted`. A plugin sees only its own, in the
 * window it runs in. Failures reject with the core's `{ code, params }` error.
 */
export interface PtyApi {
  /** Starts the shell, in `cwd` or the window's project. */
  create(options?: { cols?: number; rows?: number; cwd?: string }): Promise<PtyInfo>;
  list(): Promise<PtyInfo[]>;
  write(id: number, data: string): Promise<void>;
  resize(id: number, cols: number, rows: number): Promise<void>;
  /** Ends the shell. */
  close(id: number): Promise<void>;
  /**
   * Hands over the output, the kept scrollback first, until the shell ends (its exit code)
   * or `signal` aborts (null). Aborting only stops reading.
   */
  attach(id: number, onData: (bytes: Uint8Array) => void, signal?: AbortSignal): Promise<number | null>;
}

/** What a module gets from the host. */
export interface PluginUiSdk {
  /** Version of this interface. */
  apiVersion: 1;
  plugin: string;
  /** The host's React. */
  React: typeof import("react");
  /** The host's components. */
  ui: Record<string, unknown>;
  /** Translates a key of the plugin. */
  t(key: string, values?: Record<string, unknown>): string;
  /** Runs a command; the core decides whether the plugin may. */
  run(command: string, args?: unknown): Promise<unknown>;
  /** Pseudo terminals (permission `process = ["@shell"]`). */
  pty: PtyApi;
}

export type ModuleDefine = (sdk: PluginUiSdk) => ComponentType;

/** Why a module could not be used. */
export class ModuleError extends Error {
  readonly code: string;

  constructor(code: string, cause?: unknown) {
    super(code, { cause });
    this.code = code;
  }
}

/** Imports the module at `url` and asks it for its component. */
export async function loadModule(
  url: string,
  sdk: PluginUiSdk,
  importer: (url: string) => Promise<unknown> = (u) => import(/* @vite-ignore */ u),
): Promise<ComponentType> {
  let module: unknown;
  try {
    module = await importer(url);
  } catch (reason) {
    throw new ModuleError("plugin.ui-module.load-failed", reason);
  }
  const define = (module as { default?: unknown } | null)?.default;
  if (typeof define !== "function") throw new ModuleError("plugin.ui-module.no-default-export");
  let component: unknown;
  try {
    component = (define as ModuleDefine)(sdk);
  } catch (reason) {
    throw new ModuleError("plugin.ui-module.define-failed", reason);
  }
  if (typeof component !== "function") throw new ModuleError("plugin.ui-module.no-component");
  return component as ComponentType;
}
