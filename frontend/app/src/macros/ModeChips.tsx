import { useTranslation } from "react-i18next";

import { useWorkbench } from "../workbench/store.ts";
import { toggleRecording, useMacros } from "./store.ts";

const CHIP = "mr-2 flex h-6 cursor-default items-center gap-1.5 rounded-control px-2 text-xs outline-none focus-visible:ring-2 focus-visible:ring-ring";

/** In the title bar: that a macro is recorded, and the way out of focus mode. */
export function ModeChips() {
  const { t } = useTranslation();
  const recording = useMacros((state) => state.recording);
  const focused = useWorkbench((state) => state.unfocused !== null);
  return (
    <>
      {recording && (
        <button type="button" onClick={() => void toggleRecording()} className={`${CHIP} bg-danger-soft text-danger`}>
          <span className="size-2 rounded-full bg-danger" />
          {t("macros.stop")}
        </button>
      )}
      {focused && (
        <button type="button" onClick={() => useWorkbench.getState().toggleFocus()} className={`${CHIP} bg-surface-2 text-fg-muted hover:bg-hover hover:text-fg`}>
          {t("workbench.leaveFocus")}
        </button>
      )}
    </>
  );
}
