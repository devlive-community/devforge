// What the user said, as written; the files it names open in the editor.

import { useMemo } from "react";
import { useTranslation } from "react-i18next";

import { partsOf } from "./fileNames.ts";
import { openPlace, pathOf, useFiles } from "./files.ts";

export function Said({ text }: { text: string }) {
  const { t } = useTranslation();
  const parts = useMemo(() => partsOf(text), [text]);
  useFiles(parts.flatMap((part) => (part.place ? [part.place.name] : [])));
  return (
    <p className="whitespace-pre-wrap break-words">
      {parts.map((part, i) => {
        const place = part.place;
        if (!place || !pathOf(place.name)) return part.text;
        return (
          <button
            key={i}
            type="button"
            title={t("ai.files.open")}
            onClick={() => void openPlace(place)}
            className="cursor-pointer rounded text-left break-all text-primary hover:underline focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
          >
            {part.text}
          </button>
        );
      })}
    </p>
  );
}
