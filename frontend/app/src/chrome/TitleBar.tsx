import { useTranslation } from "react-i18next";

import { usesNativeWindowControls } from "../boot.ts";
import { VersionBadge } from "./VersionBadge.tsx";
import { WindowControls } from "./WindowControls.tsx";

/** The window's title bar. Empty space drags the window; a double click maximizes it. */
export function TitleBar() {
  const { t } = useTranslation();
  const native = usesNativeWindowControls();
  return (
    <header
      data-tauri-drag-region
      className="flex h-10 shrink-0 items-center border-b border-border bg-chrome"
    >
      {/* Room for the macOS traffic lights (window.rs `traffic_light_position`). */}
      <div data-tauri-drag-region className={native ? "w-20 shrink-0" : "w-3 shrink-0"} />
      <span data-tauri-drag-region className="truncate font-medium text-fg">
        {t("app.name")}
      </span>
      <VersionBadge />
      <div data-tauri-drag-region className="h-full flex-1" />
      {!native && <WindowControls />}
    </header>
  );
}
