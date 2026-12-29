// The part of an editor's pane where a preview of its text is shown.

import { cn } from "@devforge/ui";
import { useEffect, useRef, type ReactNode } from "react";
import { useTranslation } from "react-i18next";

import { ShareHandle } from "../editor/ShareHandle.tsx";
import type { PreviewLayout } from "./layoutModel.ts";
import { setPreviewShare, usePreviewShare } from "./layouts.ts";

interface Props {
  path: string;
  layout: PreviewLayout;
  focus: boolean;
  /** Asked when it would take the focus. */
  mayFocus: () => boolean;
  children: ReactNode;
}

export function PreviewPanel({ path, layout, focus, mayFocus, children }: Props) {
  const { t } = useTranslation();
  const share = usePreviewShare(path);
  const panel = useRef<HTMLDivElement>(null);
  const alone = layout === "only";
  // Without the text the keys scroll the preview.
  useEffect(() => {
    if (alone && focus && mayFocus()) (panel.current?.querySelector<HTMLElement>('[tabindex="0"]') ?? panel.current)?.focus({ preventScroll: true });
  }, [alone, focus]);
  return (
    <>
      {!alone && (
        <ShareHandle row={layout === "beside"} ratio={1 - share} label={t("editor.preview.resize")} onRatio={(ratio) => setPreviewShare(path, 1 - ratio)} />
      )}
      <div
        ref={panel}
        tabIndex={-1}
        style={alone ? undefined : { flexBasis: `${share * 100}%` }}
        className={cn("flex min-h-0 min-w-0 flex-col bg-surface outline-none", alone ? "flex-1" : "shrink-0 grow-0")}
      >
        {children}
      </div>
    </>
  );
}
