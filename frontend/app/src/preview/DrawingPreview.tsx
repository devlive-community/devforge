// An SVG file as it looks, beside its text. As an image nothing in it can run or load.

import type { Editor } from "@devforge/editor";
import { useMemo } from "react";

import { Picture } from "./Picture.tsx";
import { PreviewPanel } from "./PreviewPanel.tsx";
import { useText } from "./useText.ts";

export function DrawingPreview({ name, editor }: { name: string; editor: Editor }) {
  const text = useText(editor);
  const url = useMemo(() => `data:image/svg+xml;charset=utf-8,${encodeURIComponent(text)}`, [text]);
  return (
    <PreviewPanel>
      <div className="flex min-h-0 flex-1 flex-col">
        <Picture url={url} name={name} />
      </div>
    </PreviewPanel>
  );
}
