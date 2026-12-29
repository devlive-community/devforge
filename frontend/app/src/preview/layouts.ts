// The layouts of the files' previews, kept for the project among the states of views.

import { create } from "zustand";

import { core } from "../dfp.ts";
import { useSettings } from "../settings/store.ts";
import { keptPreviews, layoutOf, shareWithin, toggled, withPreview, type KeptPreviews, type PreviewLayout } from "./layoutModel.ts";

export const PREVIEWS = "editor.previews";
const KEPT = "editor#previews";
const SAVE_DELAY_MS = 300;

interface Previews {
  files: KeptPreviews;
  /** Files whose text is shown for now though only their preview is wanted: a place in it was asked for. */
  peeking: Record<string, boolean>;
}

const usePreviews = create<Previews>()(() => ({ files: {}, peeking: {} }));

let timer: ReturnType<typeof setTimeout> | undefined;

function save(): void {
  clearTimeout(timer);
  timer = setTimeout(() => {
    void core()
      ?.then((client) => client?.request("views/saveState", { view: KEPT, state: usePreviews.getState().files }))
      .catch(() => undefined);
  }, SAVE_DELAY_MS);
}

const kinds = () => useSettings.getState().values[PREVIEWS];

/** Loads what the project kept; what was chosen meanwhile stays. */
export async function connectPreviews(): Promise<void> {
  const client = await core();
  const kept = keptPreviews(await client?.request("views/state", { view: KEPT }).catch(() => null));
  usePreviews.setState(({ files }) => ({ files: { ...kept, ...files } }));
}

/** The layout of the file at `path` as it is on screen. */
export function usePreviewLayout(path: string): PreviewLayout {
  const values = useSettings((state) => state.values[PREVIEWS]);
  return usePreviews((state) => {
    const layout = layoutOf(state.files, values, path);
    return layout === "only" && state.peeking[path] ? "beside" : layout;
  });
}

export const usePreviewShare = (path: string) => usePreviews((state) => state.files[path]?.share ?? 0.5);

export function setPreviewLayout(path: string, layout: PreviewLayout): void {
  usePreviews.setState(({ files, peeking }) => ({
    files: withPreview(files, path, { layout }),
    peeking: { ...peeking, [path]: false },
  }));
  save();
}

export const togglePreview = (path: string) => setPreviewLayout(path, toggled(usePreviews.getState().files, kinds(), path));

export function setPreviewShare(path: string, share: number): void {
  usePreviews.setState(({ files }) => ({ files: withPreview(files, path, { share: shareWithin(share) }) }));
  save();
}

/** Shows the text of the file at `path` beside its preview for now, if only the preview is shown. */
export function peekAtText(path: string): void {
  const { files, peeking } = usePreviews.getState();
  if (layoutOf(files, kinds(), path) === "only" && !peeking[path]) {
    usePreviews.setState({ peeking: { ...peeking, [path]: true } });
  }
}

/** Ends what `peekAtText` began. */
export function endPeek(path: string): void {
  if (usePreviews.getState().peeking[path]) usePreviews.setState(({ peeking }) => ({ peeking: { ...peeking, [path]: false } }));
}

/** The layout of the file at `path` now. */
export const previewLayout = (path: string): PreviewLayout => layoutOf(usePreviews.getState().files, kinds(), path);
