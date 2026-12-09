import type { ReactNode } from "react";

import { usesNativeWindowControls } from "../boot.ts";
import { AppMenu } from "./AppMenu.tsx";
import { WindowControls } from "./WindowControls.tsx";

/**
 * The window's title bar. Empty space drags the window; a double click maximizes it. Where the
 * system has no menu bar of its own, the main menu sits here.
 */
export function TitleBar({ title, actions }: { title: string; actions?: ReactNode }) {
  const native = usesNativeWindowControls();
  return (
    <header
      data-tauri-drag-region
      className="flex h-10 shrink-0 items-center border-b border-border bg-chrome"
    >
      {/* Room for the macOS traffic lights (window.rs `traffic_light_position`). */}
      <div data-tauri-drag-region className={native ? "w-20 shrink-0" : "w-1 shrink-0"} />
      {!native && <AppMenu />}
      <span data-tauri-drag-region className={native ? "truncate font-medium text-fg" : "ml-3 truncate font-medium text-fg"}>
        {title}
      </span>
      <div data-tauri-drag-region className="h-full flex-1" />
      {actions && <div className="flex shrink-0 items-center px-2">{actions}</div>}
      {!native && <WindowControls />}
    </header>
  );
}
