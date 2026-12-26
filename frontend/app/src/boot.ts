// What the desktop shell hands the page before any script runs (window.rs `boot_script`).

import { framed, host } from "./shell.ts";

export type ThemePreference = "system" | "light" | "dark";

export interface ProjectInfo {
  path: string;
  name: string;
}

/** What the window shows. */
export type View = { kind: "welcome" } | { kind: "project"; project: ProjectInfo };

export interface Boot {
  os: string;
  theme: ThemePreference;
  /** A plugin's theme colors over the platform's, by token name (see themes.rs). */
  colors?: Record<string, string>;
  view: View;
  /** The computer the project is on, when that is another one. */
  remote?: string;
}

declare global {
  interface Window {
    __DEVFORGE_BOOT__?: Boot;
  }
}

let own: Boot | undefined;

/** The boot data, or defaults when the page runs outside the desktop shell. */
export function boot(): Boot {
  // A page in a frame is told by the one around it (shell.ts).
  own ??= (framed === null ? undefined : host?.boot(framed)) ?? window.__DEVFORGE_BOOT__;
  return own ?? { os: "web", theme: "system", view: { kind: "welcome" } };
}

/** macOS keeps its traffic lights; the page leaves room for them instead of drawing controls. */
export function usesNativeWindowControls(): boolean {
  return boot().os === "macos";
}
