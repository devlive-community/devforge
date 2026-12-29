import { useDrawnFile } from "../markdown/blocks.ts";
import { previewKind, type PreviewKind } from "./kinds.ts";

/** The preview the text at `path` can have, by the page itself or as one block a plugin draws. */
export function usePreviewKind(path: string): PreviewKind | "block" | null {
  const drawn = useDrawnFile(path);
  return previewKind(path) ?? (drawn ? "block" : null);
}
