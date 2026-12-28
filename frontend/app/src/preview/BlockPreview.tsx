// A file that is one block a plugin draws, such as a diagram, as it looks beside its text.

import type { Editor } from "@devforge/editor";
import type { Drawing } from "@devforge/plugin-ui";
import { useEffect, useState } from "react";

import { drawingUrl, followDrawing } from "../markdown/blocks.ts";
import { Picture } from "./Picture.tsx";
import { PreviewPanel } from "./PreviewPanel.tsx";
import { useText } from "./useText.ts";

export function BlockPreview({ path, name, editor }: { path: string; name: string; editor: Editor }) {
  const text = useText(editor);
  // The last picture stays while what is typed cannot be drawn.
  const [drawing, setDrawing] = useState<Drawing | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  useEffect(() => {
    if (!text.trim()) {
      setDrawing(null);
      setProblem(null);
      return;
    }
    return followDrawing(path, text, (drawn) => {
      if ("drawing" in drawn) setDrawing(drawn.drawing);
      setProblem("problem" in drawn ? drawn.problem : null);
    });
  }, [path, text]);
  return (
    <PreviewPanel>
      {problem && (
        <p role="status" className="max-h-40 shrink-0 overflow-auto border-b border-border px-3 py-2 pr-12 font-mono text-[12px] whitespace-pre-wrap text-danger select-text">
          {problem}
        </p>
      )}
      <div className="flex min-h-0 flex-1 flex-col">{drawing && <Picture url={drawingUrl(drawing)} name={name} plain />}</div>
    </PreviewPanel>
  );
}
