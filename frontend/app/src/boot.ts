// What the desktop shell hands the page before any script runs (window.rs `boot_script`).

export type ThemePreference = "system" | "light" | "dark";

export interface Boot {
  os: string;
  theme: ThemePreference;
}

declare global {
  interface Window {
    __DEVFORGE_BOOT__?: Boot;
  }
}

/** The boot data, or defaults when the page runs outside the desktop shell. */
export function boot(): Boot {
  return window.__DEVFORGE_BOOT__ ?? { os: "web", theme: "system" };
}

/** macOS keeps its traffic lights; the page leaves room for them instead of drawing controls. */
export function usesNativeWindowControls(): boolean {
  return boot().os === "macos";
}
