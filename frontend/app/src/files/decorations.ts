// The marks plugins put on the project's files (see decorationIndex.ts), kept current from
// `files/decorations`: the project view, editor tabs and file lists color names by them.

import { create } from "zustand";

import { boot } from "../boot.ts";
import { core } from "../dfp.ts";
import { buildIndex, decorationOf, type Decoration, type DecorationEntry, type DecorationIndex } from "./decorationIndex.ts";

interface DecorationStore {
  index: DecorationIndex;
}

const sets = new Map<string, DecorationEntry[]>();

function root(): string | null {
  const view = boot().view;
  return view.kind === "project" ? view.project.path : null;
}

export const useDecorations = create<DecorationStore>()(() => ({
  index: buildIndex(sets, ""),
}));

function rebuild(): void {
  useDecorations.setState({ index: buildIndex(sets, root() ?? "") });
}

/** The mark of `path` now. */
export function currentDecoration(path: string): Decoration | null {
  return decorationOf(useDecorations.getState().index, path);
}

/** The mark of `path`, following changes. */
export function useDecoration(path: string | null | undefined): Decoration | null {
  return useDecorations((state) => (path ? decorationOf(state.index, path) : null));
}

export async function connectDecorations(): Promise<void> {
  const project = root();
  const client = await core();
  if (!client || !project) return;
  client.subscribe("files/decorations", (params) => {
    const { plugin, project: of, entries } = (params ?? {}) as { plugin?: string; project?: string; entries?: DecorationEntry[] };
    if (typeof plugin !== "string" || of !== project) return;
    if (entries && entries.length > 0) sets.set(plugin, entries);
    else sets.delete(plugin);
    rebuild();
  });
  const known = await client.request<{ plugin: string; entries: DecorationEntry[] }[]>("files/decorations", null).catch(() => []);
  for (const { plugin, entries } of known) sets.set(plugin, entries);
  rebuild();
}
