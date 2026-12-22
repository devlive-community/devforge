// Which places of the output are files of the project: asked of the core as they show up, so
// that only what can be opened is linked.

import { create } from "zustand";

import { core } from "../dfp.ts";
import { openFile } from "../editor/store.ts";
import type { Piece } from "./ansi.ts";
import { compile, finder, keyOf, type Link, type Place, type Target } from "./links.ts";

interface LinkStore {
  find: (pieces: readonly Piece[]) => Link[];
  /** The file of each place asked about (`keyOf`); null for one that is not the project's. */
  files: Record<string, string | null>;
}

export const useLinks = create<LinkStore>()(() => ({ find: finder([]), files: {} }));

/** Places to ask about at once, and how long more are waited for. */
const MOST_ASKED = 1_000;
const ASK_AFTER_MS = 50;
const asked = new Set<string>();
let waiting: Place[] = [];
let asking: ReturnType<typeof setTimeout> | null = null;

async function ask(): Promise<void> {
  asking = null;
  const places = waiting.slice(0, MOST_ASKED);
  waiting = waiting.slice(MOST_ASKED);
  if (waiting.length > 0) asking = setTimeout(() => void ask(), ASK_AFTER_MS);
  const client = await core();
  const found = await client?.request<(string | null)[]>("console/locate", { places }).catch(() => undefined);
  if (!found) {
    for (const place of places) asked.delete(keyOf(place));
    return;
  }
  const files = Object.fromEntries(places.map((place, i) => [keyOf(place), found[i] ?? null]));
  useLinks.setState((state) => ({ files: { ...state.files, ...files } }));
}

/** Asks about the places of `links` not asked about yet. */
export function lookUp(links: readonly Link[]): void {
  for (const { target } of links) {
    if (target.kind !== "place" || asked.has(keyOf(target.place))) continue;
    asked.add(keyOf(target.place));
    waiting.push(target.place);
  }
  if (waiting.length > 0) asking ??= setTimeout(() => void ask(), ASK_AFTER_MS);
}

/** Forgets the places found: files come and go between runs. */
export function forgetPlaces(): void {
  asked.clear();
  useLinks.setState({ files: {} });
}

export function follow(target: Target): void {
  if (target.kind === "url") {
    void core()
      ?.then((client) => client.request("shell/openUrl", { url: target.url }))
      .catch(() => undefined);
    return;
  }
  const path = useLinks.getState().files[keyOf(target.place)];
  if (!path) return;
  const at = target.column - 1;
  void openFile(path, { reveal: { line: target.line - 1, from: at, to: at } });
}

/** Takes the plugins' patterns, now and whenever the plugins change. */
export async function connectLinks(): Promise<void> {
  const client = await core();
  if (!client) return;
  const load = async () => {
    const filters = await client.request<{ pattern: string }[]>("console/filters", null).catch(() => []);
    useLinks.setState({ find: finder(compile(filters.map((f) => f.pattern))) });
  };
  client.subscribe("plugins/changed", () => void load());
  await load();
}
