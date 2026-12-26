import { CaptionButton } from "@devforge/ui";
import { Copy, Minus, Square, X } from "lucide-react";
import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";

import { inShell, shellWindow } from "../shell.ts";

/** Minimize, maximize/restore and close, for windows without native decorations. */
export function WindowControls() {
  const { t } = useTranslation();
  const [maximized, setMaximized] = useState(false);

  useEffect(() => {
    if (!inShell()) return;
    const window = shellWindow();
    let disposed = false;
    const refresh = () =>
      void window.isMaximized().then((value) => {
        if (!disposed) setMaximized(value);
      });
    refresh();
    const unlisten = window.onResized(refresh);
    return () => {
      disposed = true;
      void unlisten.then((stop) => stop());
    };
  }, []);

  const run = (action: (window: ReturnType<typeof shellWindow>) => Promise<void>) => () => {
    if (inShell()) void action(shellWindow());
  };

  return (
    <div className="flex h-full">
      <CaptionButton label={t("window.minimize")} onClick={run((w) => w.minimize())}>
        <Minus size={14} strokeWidth={1.5} />
      </CaptionButton>
      <CaptionButton
        label={maximized ? t("window.restore") : t("window.maximize")}
        onClick={run((w) => w.toggleMaximize())}
      >
        {maximized ? <Copy size={12} strokeWidth={1.5} /> : <Square size={12} strokeWidth={1.5} />}
      </CaptionButton>
      <CaptionButton label={t("window.close")} danger onClick={run((w) => w.close())}>
        <X size={15} strokeWidth={1.5} />
      </CaptionButton>
    </div>
  );
}
