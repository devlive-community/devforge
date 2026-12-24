// Which places of the output are files of the project: asked of the core as they show up, so
// that only what can be opened is linked.

import { create } from "zustand";

import { core } from "../dfp.ts";
import { openFile } from "../editor/store.ts";
import type { Piece } from "./ansi.ts";
import { compile, finder, keyOf, linksOfLine, pathsOfLine, type Link, type Place, type Target } from "./links.ts";

interface LinkStore {
  find: (pieces: readonly Piece[]) => Link[];
  /** The plugins' patterns `find` looks for. */
  filters: readonly RegExp[];
  /** The file of each place asked about (`keyOf`); null for one that is not the project's. */
  files: Record<string, string | null>;
}

export const useLinks = create<LinkStore>()(() => ({ find: finder([]), filters: [], files: {} }));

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

function openAt(path: string, { line, column }: { line: number; column: number }): void {
  const at = column - 1;
  void openFile(path, { reveal: { line: line - 1, from: at, to: at } });
}

export function openUrl(url: string): void {
  void core()
    ?.then((client) => client.request("shell/openUrl", { url }))
    .catch(() => undefined);
}

export function follow(target: Target): void {
  if (target.kind === "url") return openUrl(target.url);
  const path = useLinks.getState().files[keyOf(target.place)];
  if (path) openAt(path, target);
}

/** A part of a line, in UTF-16 units, that opens something. */
export interface LineLink {
  start: number;
  end: number;
  open: () => void;
}

/**
 * The web addresses and files a line of a program's output names, for plugins that show output
 * of their own. `folder` is where the program ran.
 */
export async function linksIn(line: string, folder?: string): Promise<LineLink[]> {
  const known = linksOfLine(line, useLinks.getState().filters);
  const links = [...known, ...pathsOfLine(line, known)].sort((a, b) => a.start - b.start);
  const places = links.flatMap(({ target }) => (target.kind === "place" ? [target.place] : []));
  let found: (string | null)[] = [];
  if (places.length > 0) {
    const client = await core();
    found = (await client?.request<(string | null)[]>("console/locate", { places, folder: folder ?? null }).catch(() => [])) ?? [];
  }
  let next = 0;
  return links.flatMap(({ start, end, target }) => {
    if (target.kind === "url") return [{ start, end, open: () => openUrl(target.url) }];
    const path = found[next++];
    return path ? [{ start, end, open: () => openAt(path, target) }] : [];
  });
}

/** Takes the plugins' patterns, now and whenever the plugins change. */
export async function connectLinks(): Promise<void> {
  const client = await core();
  if (!client) return;
  const load = async () => {
    const filters = await client.request<{ pattern: string }[]>("console/filters", null).catch(() => []);
    const patterns = compile(filters.map((f) => f.pattern));
    useLinks.setState({ find: finder(patterns), filters: patterns });
  };
  client.subscribe("plugins/changed", () => void load());
  await load();
}
