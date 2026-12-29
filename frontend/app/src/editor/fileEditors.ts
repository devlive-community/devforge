// The editors plugins bring for kinds of files (`fileEditors/list`), and which tabs show their
// text instead.

import { create } from "zustand";

import { core, follow } from "../dfp.ts";
import { loadNamespaces } from "../i18n.ts";
import { useSettings } from "../settings/store.ts";
import { editorFor, type FileEditorInfo } from "./fileEditorFor.ts";
import { treatedPath } from "./fileKinds.ts";
import { FILE_TYPES } from "./openWith.ts";

interface FileEditors {
  editors: FileEditorInfo[];
  /** The tabs, by key, whose text the user wants to see. */
  asText: Record<string, boolean>;
}

export const useFileEditors = create<FileEditors>()(() => ({ editors: [], asText: {} }));

let started = false;
let asked = 0;

async function load(): Promise<void> {
  const turn = (asked += 1);
  try {
    const client = await core();
    const editors = (await client?.request<FileEditorInfo[]>("fileEditors/list")) ?? [];
    if (client && editors.length > 0) await loadNamespaces(client, [...new Set(editors.map(({ plugin }) => plugin))]);
    if (turn === asked) useFileEditors.setState({ editors });
  } catch (reason) {
    console.warn("fileEditors/list", reason);
  }
}

/** The plugin's editor of the file at `path`, if any. */
export function useFileEditor(path: string, binary = false): FileEditorInfo | null {
  if (!started) {
    started = true;
    follow("fileEditors/changed", () => void load());
    void load();
  }
  const types = useSettings((state) => state.values[FILE_TYPES]);
  return useFileEditors((state) => editorFor(state.editors, treatedPath(types, path), binary));
}

export function showAsText(tab: string, text: boolean): void {
  useFileEditors.setState((state) => ({ asText: { ...state.asText, [tab]: text } }));
}
