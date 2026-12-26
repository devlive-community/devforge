import type { ReactNode } from "react";

import { usesNativeWindowControls } from "../boot.ts";
import { ProjectTabs } from "../projects/ProjectTabs.tsx";
import { AppMenu } from "./AppMenu.tsx";
import { WindowControls } from "./WindowControls.tsx";

/**
 * The window's title bar. Empty space drags the window; a double click maximizes it. Where the
 * system has no menu bar of its own, the main menu sits here.
 */
export function TitleBar({ title, host, actions }: { title: string; host?: string | undefined; actions?: ReactNode }) {
  const native = usesNativeWindowControls();
  return (
    <header
      data-tauri-drag-region
      className="flex h-10 shrink-0 items-center border-b border-border bg-chrome"
    >
      {/* Room for the macOS traffic lights (window.rs `traffic_light_position`), which keep their size when the page is zoomed. */}
      <div data-tauri-drag-region className={native ? "shrink-0" : "w-1 shrink-0"} style={native ? { width: "calc(80px / var(--df-zoom, 1))" } : undefined} />
      {!native && <AppMenu />}
      <div data-tauri-drag-region className={native ? "flex min-w-0 items-center" : "ml-2 flex min-w-0 items-center"}>
        <ProjectTabs title={title} />
      </div>
      {host && (
        <span data-tauri-drag-region className="ml-2 shrink-0 rounded-control bg-primary-soft px-1.5 py-0.5 text-xs text-primary">
          {host}
        </span>
      )}
      <div data-tauri-drag-region className="h-full flex-1" />
      {actions && <div className="flex shrink-0 items-center px-2">{actions}</div>}
      {!native && <WindowControls />}
    </header>
  );
}
