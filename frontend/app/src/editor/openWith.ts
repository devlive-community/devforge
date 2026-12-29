// Asking how to open files of a kind, and keeping the answer.

import { create } from "zustand";

import { core } from "../dfp.ts";
import { useSettings } from "../settings/store.ts";
import { kindOf, wayFor, waysOf, type Way } from "./fileKinds.ts";

export const FILE_TYPES = "editor.fileTypes";

/** What files can be opened as (`fileTypes/list`). */
export interface Ways {
  kinds: { name: string; ending: string }[];
  /** Whether something shows the bytes of any file. */
  bytes: boolean;
}

interface Question {
  path: string;
  kind: string;
  way: Way | null;
  ways: Ways;
  answer: (way: Way | null) => void;
}

export const useOpenWith = create<{ question: Question | null }>()(() => ({ question: null }));

export async function loadWays(): Promise<Ways> {
  const client = await core();
  return (await client?.request<Ways>("fileTypes/list")) ?? { kinds: [], bytes: false };
}

/** Asks how to open files such as the one at `path` and keeps it; gives null when nothing was chosen. */
export async function askWay(path: string): Promise<Way | null> {
  useOpenWith.getState().question?.answer(null);
  const client = await core();
  if (!client) return null;
  const ways = await loadWays();
  const { values } = useSettings.getState();
  const way = await new Promise<Way | null>((answer) => {
    useOpenWith.setState({ question: { path, kind: kindOf(path), way: wayFor(values[FILE_TYPES], path), ways, answer } });
  });
  useOpenWith.setState({ question: null });
  if (way === null) return null;
  const kept = { ...waysOf(useSettings.getState().values[FILE_TYPES]), [kindOf(path)]: way };
  await client.request("settings/set", { key: FILE_TYPES, value: kept });
  // The page is told of it only later, and opens the file now.
  useSettings.setState((state) => ({ values: { ...state.values, [FILE_TYPES]: kept } }));
  return way;
}
