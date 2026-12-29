// How files are shown other than as text.

import { isMarkdown } from "../markdown/paths.ts";

export type PreviewKind = "markdown" | "table" | "drawing";

/** The usual endings of the files the page itself has a preview for. */
export const PREVIEWED = [".md", ".csv", ".tsv", ".svg"];

/** The preview the text at `path` can have beside its editor. */
export function previewKind(path: string): PreviewKind | null {
  if (isMarkdown(path)) return "markdown";
  if (/\.(csv|tsv)$/i.test(path)) return "table";
  return /\.svg$/i.test(path) ? "drawing" : null;
}

/** Whether the file at `path` is a picture without a text; files.rs reads these. */
export const isPicture = (path: string) => /\.(png|jpe?g|gif|webp|avif|bmp|ico)$/i.test(path);
