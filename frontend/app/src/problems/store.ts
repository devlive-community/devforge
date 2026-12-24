// Inspecting the project's code; what was found stays while its window is hidden.

import { create } from "zustand";

import { core } from "../dfp.ts";
import { errorText } from "../errors.ts";
import { loadNamespaces } from "../i18n.ts";
import { openToolWindow } from "../workbench/openToolWindow.ts";
import type { FileProblems } from "./list.ts";

interface Summary {
  files: number;
  problems: number;
  limited: boolean;
  failed: string[];
}

interface ProblemsStore {
  running: boolean;
  /** Files looked at, of all. */
  done: number;
  total: number;
  files: FileProblems[];
  /** Null until an inspection is complete. */
  summary: Summary | null;
  failure: string | null;
}

const NOTHING = { done: 0, total: 0, files: [], summary: null, failure: null };

export const useProblems = create<ProblemsStore>()(() => ({ running: false, ...NOTHING }));

let current: AbortController | null = null;

/** Stops the inspection; what it found stays. */
export function stopInspection(): void {
  current?.abort();
  current = null;
  useProblems.setState({ running: false });
}

export async function inspectProject(): Promise<void> {
  stopInspection();
  const own = new AbortController();
  current = own;
  useProblems.setState({ running: true, ...NOTHING });
  const set = (change: Partial<ProblemsStore>) => {
    if (!own.signal.aborted) useProblems.setState(change);
  };
  try {
    const client = await core();
    if (!client) return set({ running: false });
    // One after the other: problems are listed once the messages they name are loaded.
    let adding = Promise.resolve();
    const add = async (files: FileProblems[]) => {
      const plugins = new Set(files.flatMap((file) => file.problems.flatMap((problem) => problem.plugin ?? [])));
      // Without its messages a problem is still worth its place.
      await loadNamespaces(client, [...plugins]).catch(() => {});
      set({ files: [...useProblems.getState().files, ...files] });
    };
    const summary = await client.request<Summary | null>("inspection/run", null, {
      signal: own.signal,
      onChunk: (chunk) => {
        const { done, total, files } = chunk as { done: number; total: number; files: FileProblems[] };
        set({ done, total });
        if (files.length > 0) adding = adding.then(() => add(files));
      },
    });
    await adding;
    set({ summary, running: false });
  } catch (reason) {
    set({ failure: errorText(reason), running: false });
  }
}

/** Inspects the project when the core asks (the menu). */
export async function connectProblems(): Promise<void> {
  const client = await core();
  client?.subscribe("inspection/open", () => {
    openToolWindow((window) => window.builtin === "problems");
    void inspectProject();
  });
}
