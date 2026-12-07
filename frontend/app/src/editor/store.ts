// The document shown in this window's editor, and the routing of the core's document
// notifications to it.

import type { ChangedParams, DocumentInfo, DocumentSync } from "@devforge/editor";
import { toast } from "@devforge/ui";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { isTauri } from "@tauri-apps/api/core";
import { create } from "zustand";

import { core } from "../dfp.ts";
import { errorText } from "../errors.ts";

interface EditorStore {
  document: DocumentInfo | null;
  dirty: boolean;
}

export const useEditor = create<EditorStore>()(() => ({ document: null, dirty: false }));

/** This window's label: the core names it as the source of our own edits. */
export function windowLabel(): string {
  return isTauri() ? getCurrentWindow().label : "web";
}

/** Syncs of the documents on screen, by document id. */
const syncs = new Map<number, DocumentSync>();

export function attachSync(id: number, sync: DocumentSync): () => void {
  syncs.set(id, sync);
  return () => {
    if (syncs.get(id) === sync) syncs.delete(id);
  };
}

/** Opens `path` in the editor, closing the document shown before. */
export async function openFile(path: string): Promise<void> {
  const client = await core();
  if (!client) return;
  try {
    const opened = await client.request<DocumentInfo>("document/open", { path });
    const previous = useEditor.getState().document;
    useEditor.setState({ document: opened, dirty: opened.dirty });
    if (previous && previous.id !== opened.id) await client.request("document/close", { id: previous.id });
  } catch (reason) {
    toast({ title: errorText(reason), tone: "danger" });
  }
}

/** Calls a `document/*` method on the shown document, reporting failures. */
export async function documentCall(method: string): Promise<void> {
  const client = await core();
  const document = useEditor.getState().document;
  if (!client || !document) return;
  try {
    await client.request(method, { id: document.id });
  } catch (reason) {
    toast({ title: errorText(reason), tone: "danger" });
  }
}

/** Follows the core's document notifications and its requests to open files. */
export async function connectEditor(): Promise<void> {
  const client = await core();
  if (!client) return;
  client.subscribe("editor/open", (params) => {
    const path = (params as { path?: unknown } | null)?.path;
    if (typeof path === "string") void openFile(path);
  });
  client.subscribe("document/changed", (params) => {
    const change = params as ChangedParams;
    syncs.get(change.id)?.remote(change);
    if (useEditor.getState().document?.id === change.id) useEditor.setState({ dirty: change.dirty });
  });
  client.subscribe("document/saved", (params) => {
    const id = (params as { id?: unknown } | null)?.id;
    if (useEditor.getState().document?.id === id) useEditor.setState({ dirty: false });
  });
}
