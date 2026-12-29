// Where the previews of files are shown until the user chooses for a file: `{ ".md": "beside" }`.

import { Select } from "@devforge/ui";
import { useTranslation } from "react-i18next";

import { useDrawnEndings } from "../markdown/blocks.ts";
import { PREVIEWED } from "../preview/kinds.ts";
import { LAYOUTS, kindLayouts, type PreviewLayout } from "../preview/layoutModel.ts";

export function PreviewLayouts({ value, disabled, onChange }: { value: unknown; disabled: boolean; onChange: (value: unknown) => void }) {
  const { t } = useTranslation();
  const chosen = kindLayouts(value);
  const kinds = [...new Set([...PREVIEWED, ...useDrawnEndings(), ...Object.keys(chosen)])];
  return (
    <div className="flex w-80 flex-col gap-1">
      {kinds.map((kind) => (
        <div key={kind} className="flex items-center gap-2">
          <span className="w-24 shrink-0 truncate font-mono text-xs text-fg">{kind}</span>
          <Select
            size="sm"
            className="min-w-0 flex-1"
            value={chosen[kind] ?? "editor"}
            options={LAYOUTS.map((layout) => ({ value: layout, label: t(`editor.preview.${layout}`) }))}
            disabled={disabled}
            aria-label={t("editor.preview.of", { kind })}
            onValueChange={(layout: string) => onChange({ ...chosen, [kind]: layout as PreviewLayout })}
          />
        </div>
      ))}
    </div>
  );
}
