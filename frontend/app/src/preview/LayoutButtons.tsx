// The buttons at the end of a group's tabs that choose where the file's preview is shown.

import { IconButton } from "@devforge/ui";
import { Columns2, Eye, Rows2, TextAlignStart, type LucideIcon } from "lucide-react";
import { useTranslation } from "react-i18next";

import { useFileEditor, useFileEditors } from "../editor/fileEditors.ts";
import type { Tab } from "../editor/layout.ts";
import { LAYOUTS, type PreviewLayout } from "./layoutModel.ts";
import { setPreviewLayout, usePreviewLayout } from "./layouts.ts";
import { usePreviewKind } from "./usePreviewKind.ts";

const ICONS: Record<PreviewLayout, LucideIcon> = { editor: TextAlignStart, beside: Columns2, below: Rows2, only: Eye };

export function LayoutButtons({ tab }: { tab: Tab }) {
  const { t } = useTranslation();
  const { path } = tab.document;
  const kind = usePreviewKind(path);
  const layout = usePreviewLayout(path);
  // A plugin's own editor shows the file instead of its text.
  const other = useFileEditor(path) !== null;
  const asText = useFileEditors((state) => state.asText[tab.key] ?? false);
  if (!kind || (other && !asText)) return null;
  return (
    <div role="group" aria-label={t("editor.preview.layout")} className="flex shrink-0 items-center gap-0.5 border-l border-border px-1.5">
      {LAYOUTS.map((choice) => {
        const Icon = ICONS[choice];
        return (
          <IconButton
            key={choice}
            size="sm"
            aria-pressed={layout === choice}
            className={layout === choice ? "bg-primary-soft text-primary" : undefined}
            label={t(`editor.preview.${choice}`)}
            icon={<Icon size={14} />}
            onClick={() => setPreviewLayout(path, choice)}
          />
        );
      })}
    </div>
  );
}
