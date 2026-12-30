// The icons of files, folders and symbols: those of the set the user chose (`appearance.icons`).

import { setSymbolPictures } from "@devforge/editor/symbols";
import { setFileIcons } from "@devforge/plugin-ui";
import { useSyncExternalStore } from "react";

import { core, follow } from "../dfp.ts";
import { useSettings } from "../settings/store.ts";
import { iconFor, type IconSet, symbolIconFor } from "./iconSet.ts";

export interface IconThemeInfo {
  id: string;
  plugin: string;
  label: string;
}

let set: IconSet | null = null;
let version = 0;
let loading = 0;
const urls = new Map<string, string>();
const listeners = new Set<() => void>();

function use(next: IconSet | null): void {
  set = next;
  urls.clear();
  version += 1;
  for (const changed of listeners) changed();
}

/** The picture of a file or folder by its name; null: the set has none, or none is used. */
export function picture(name: string, folder: boolean, open: boolean): string | null {
  return set && address(set, iconFor(set, name, folder, open));
}

/** The picture of a symbol by its kind; null: the set has none, or none is used. */
export function symbolPicture(kind: string): string | null {
  const icon = set && symbolIconFor(set, kind);
  return set && icon && address(set, icon);
}

const subscribe = (changed: () => void) => {
  listeners.add(changed);
  return () => listeners.delete(changed);
};

/** As `symbolPicture`, and again when other icons are used. */
export const useSymbolPicture = (kind: string): string | null => useSyncExternalStore(subscribe, () => symbolPicture(kind));

/** The icon of `set` called `icon`, as the address of an image. */
function address(set: IconSet, icon: string): string {
  let url = urls.get(icon);
  if (url === undefined) {
    url = `data:image/svg+xml,${encodeURIComponent(set.pictures[icon] ?? "")}`;
    urls.set(icon, url);
  }
  return url;
}

/** The set the setting names among `sets`; none for the platform's own icons. */
export function chosen(setting: unknown, sets: IconThemeInfo[]): IconThemeInfo | undefined {
  if (setting === "none") return undefined;
  // One whose plugin is gone reads as `auto`.
  return sets.find((one) => one.id === setting) ?? sets[0];
}

async function load(): Promise<void> {
  const request = ++loading;
  const client = await core();
  if (!client) return;
  try {
    const one = chosen(useSettings.getState().values["appearance.icons"], await client.request<IconThemeInfo[]>("iconThemes/list"));
    const next = one ? await client.request<IconSet>("iconThemes/get", { id: one.id }) : null;
    if (request === loading) use(next);
  } catch (reason) {
    console.warn("loading the icons failed", reason);
  }
}

/** Draws files and symbols with the chosen icons, and follows changes of the setting and of plugins. */
export function connectFileIcons(): void {
  setFileIcons({
    subscribe,
    version: () => version,
    picture,
  });
  setSymbolPictures(symbolPicture);
  follow("iconThemes/changed", () => void load());
  useSettings.subscribe((state, before) => {
    if (state.values["appearance.icons"] !== before.values["appearance.icons"]) void load();
  });
  void load();
}
