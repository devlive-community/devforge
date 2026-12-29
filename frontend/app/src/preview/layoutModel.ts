// Where the preview of a file is shown: per file as the user last chose, else as files of its
// kind are (`editor.previews`), else not at all.

import { kindOf } from "../editor/fileKinds.ts";

export const LAYOUTS = ["editor", "beside", "below", "only"] as const;
export type PreviewLayout = (typeof LAYOUTS)[number];

export interface KeptPreview {
  layout?: PreviewLayout;
  /** The layout that last showed the preview, which showing it again gives back. */
  last?: PreviewLayout;
  /** The preview's part of the pane, of 1. */
  share?: number;
}

export type KeptPreviews = Record<string, KeptPreview>;

/** How many files a project remembers; those changed longest ago are forgotten. */
export const MOST_FILES = 300;
const LEAST_SHARE = 0.15;

export const isLayout = (value: unknown): value is PreviewLayout => LAYOUTS.includes(value as PreviewLayout);

export const shareWithin = (share: number) => Math.min(1 - LEAST_SHARE, Math.max(LEAST_SHARE, share));

const entriesOf = (value: unknown): [string, unknown][] =>
  typeof value === "object" && value !== null && !Array.isArray(value) ? Object.entries(value) : [];

/** The layouts the setting `value` gives kinds of files, by their endings. */
export const kindLayouts = (value: unknown): Record<string, PreviewLayout> =>
  Object.fromEntries(entriesOf(value).filter((entry): entry is [string, PreviewLayout] => isLayout(entry[1])));

/** What was kept for a project, without what is not understood. */
export function keptPreviews(value: unknown): KeptPreviews {
  const kept: KeptPreviews = {};
  for (const [path, entry] of entriesOf(value)) {
    const { layout, last, share } = Object.fromEntries(entriesOf(entry));
    kept[path] = {
      ...(isLayout(layout) && { layout }),
      ...(isLayout(last) && { last }),
      ...(typeof share === "number" && Number.isFinite(share) && { share: shareWithin(share) }),
    };
  }
  return kept;
}

/** The layout of the file at `path`. */
export const layoutOf = (kept: KeptPreviews, kinds: unknown, path: string): PreviewLayout =>
  kept[path]?.layout ?? kindLayouts(kinds)[kindOf(path)] ?? "editor";

/** What showing or hiding the preview of the file at `path` gives. */
export function toggled(kept: KeptPreviews, kinds: unknown, path: string): PreviewLayout {
  if (layoutOf(kept, kinds, path) !== "editor") return "editor";
  const usual = kept[path]?.last ?? kindLayouts(kinds)[kindOf(path)];
  return usual && usual !== "editor" ? usual : "beside";
}

/** `kept` with `change` to the file at `path`, now the one changed last. */
export function withPreview(kept: KeptPreviews, path: string, change: KeptPreview): KeptPreviews {
  const { [path]: before, ...others } = kept;
  const next = { ...before, ...change };
  if (change.layout && change.layout !== "editor") next.last = change.layout;
  return { ...Object.fromEntries(Object.entries(others).slice(1 - MOST_FILES)), [path]: next };
}
