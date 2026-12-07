import { isTauri } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { Copy, Minus, Square, X } from "lucide-react";
import { useEffect, useState, type ReactNode } from "react";
import { useTranslation } from "react-i18next";

/** Minimize, maximize/restore and close, for windows without native decorations. */
export function WindowControls() {
  const { t } = useTranslation();
  const [maximized, setMaximized] = useState(false);

  useEffect(() => {
    if (!isTauri()) return;
    const window = getCurrentWindow();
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

  const run = (action: (window: ReturnType<typeof getCurrentWindow>) => Promise<void>) => () => {
    if (isTauri()) void action(getCurrentWindow());
  };

  return (
    <div className="flex h-full">
      <ControlButton label={t("window.minimize")} onClick={run((w) => w.minimize())}>
        <Minus size={14} strokeWidth={1.5} />
      </ControlButton>
      <ControlButton
        label={maximized ? t("window.restore") : t("window.maximize")}
        onClick={run((w) => w.toggleMaximize())}
      >
        {maximized ? <Copy size={12} strokeWidth={1.5} /> : <Square size={12} strokeWidth={1.5} />}
      </ControlButton>
      <ControlButton label={t("window.close")} danger onClick={run((w) => w.close())}>
        <X size={15} strokeWidth={1.5} />
      </ControlButton>
    </div>
  );
}

function ControlButton(props: {
  label: string;
  danger?: boolean;
  onClick: () => void;
  children: ReactNode;
}) {
  const hover = props.danger ? "hover:bg-danger hover:text-on-danger" : "hover:bg-hover";
  return (
    <button
      type="button"
      aria-label={props.label}
      title={props.label}
      onClick={props.onClick}
      className={`flex h-full w-11 items-center justify-center text-fg-muted outline-none hover:text-fg focus-visible:bg-hover ${hover}`}
    >
      {props.children}
    </button>
  );
}
