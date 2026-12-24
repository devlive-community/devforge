// The right half of an editor, where a preview of its text is shown.

import { useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { useTranslation } from "react-i18next";

import { Splitter } from "../workbench/Splitter.tsx";

const LEAST_WIDTH = 160;

export function PreviewPanel({ children }: { children: ReactNode }) {
  const { t } = useTranslation();
  const panel = useRef<HTMLDivElement>(null);
  const [width, setWidth] = useState<number | null>(null);

  useLayoutEffect(() => {
    const all = panel.current?.parentElement?.clientWidth ?? 0;
    if (all > 0) setWidth(Math.round(all / 2));
  }, []);

  return (
    <>
      <Splitter
        anchor="right"
        size={width ?? 0}
        label={t("editor.preview.resize")}
        onResize={(size) => {
          const all = panel.current?.parentElement?.clientWidth ?? 0;
          setWidth(Math.round(Math.max(LEAST_WIDTH, Math.min(size, all - LEAST_WIDTH))));
        }}
      />
      <div ref={panel} style={{ width: width ?? "50%" }} className="flex min-h-0 max-w-[85%] shrink-0 flex-col bg-surface">
        {children}
      </div>
    </>
  );
}
