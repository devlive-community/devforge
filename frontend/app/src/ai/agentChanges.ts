// The files the agent changed and the user has not looked at yet (`aiAgent/changes`): listed in
// the agent's window, marked in their editors, accepted or put back in either.

import { toast } from "@devforge/ui";
import type { AgentChangeHandlers, Editor } from "@devforge/editor";
import i18next from "i18next";
import { create } from "zustand";

import { core } from "../dfp.ts";
import { closeTab, openFile, useEditor } from "../editor/store.ts";
import { errorText } from "../errors.ts";
import { workspace } from "./store.ts";

export interface ChangedFile {
  /** The whole path. */
  path: string;
  status: "added" | "deleted" | "modified";
}

export const useAgentChanges = create<{ files: ChangedFile[] }>()(() => ({ files: [] }));

/** How long typing rests before what it did to a base is kept. */
const KEEP_PAUSE_MS = 400;

async function request<T>(method: string, params: unknown): Promise<T | undefined> {
  try {
    const client = await core();
    return client ? await client.request<T>(method, params) : undefined;
  } catch (reason) {
    toast({ title: errorText(reason), tone: "danger" });
    return undefined;
  }
}

let following = false;

/** Loads the files that wait and follows them; once. */
export async function followAgentChanges(): Promise<void> {
  const client = await core();
  if (!client || following) return;
  following = true;
  client.subscribe("aiAgent/changed", () => void refreshAgentChanges());
  await refreshAgentChanges();
}

export async function refreshAgentChanges(): Promise<void> {
  const files = await request<ChangedFile[]>("aiAgent/changes", { workspace: workspace() });
  if (files) useAgentChanges.setState({ files });
}

export async function acceptFiles(paths: readonly string[]): Promise<void> {
  for (const path of paths) await request("aiAgent/acceptChanges", { path });
}

/** Puts files back as they were; the tabs of those the agent made close. */
export async function putBackFiles(files: readonly ChangedFile[]): Promise<void> {
  for (const file of files) {
    if ((await request("aiAgent/putBack", { path: file.path })) === undefined) continue;
    if (file.status === "added") await closeFile(file.path);
  }
}

async function closeFile(path: string): Promise<void> {
  for (const group of Object.values(useEditor.getState().layout.groups)) {
    for (const tab of group.tabs.filter((t) => t.document.path === path)) await closeTab(group.id, tab.key);
  }
}

/** Files asked to be shown at their first change, until an editor has marked it. */
const wanted = new Set<string>();
/** How the open editors go to their first change, by path; false when they have none. */
const goers = new Map<string, () => boolean>();

/** Shows `path` in the editor, at `text` when it still holds it, else at its first change. */
export async function openAt(path: string, text?: string): Promise<void> {
  if (text) {
    await openFile(path, { reveal: { line: 0, from: 0, to: 0, text } });
    return;
  }
  wanted.add(path);
  await openFile(path);
  if (goers.get(path)?.()) wanted.delete(path);
}

/**
 * Marks in `editor` what the agent changed in `path`, as long as something waits. `sent` waits
 * until typing has reached the core. Returns how to stop.
 */
export function markAgentChanges(editor: Editor, path: string, sent: () => Promise<unknown>): () => void {
  let live = true;
  let timer: ReturnType<typeof setTimeout> | undefined;
  /** What the user did here and the core has not heard of. */
  let unsent: { base: string; putBack: boolean } | null = null;
  let added = false;
  let stop: (() => void) | undefined;
  const send = async () => {
    clearTimeout(timer);
    await sent();
    const what = unsent;
    unsent = null;
    if (what) await request("aiAgent/acceptChanges", { path, ...what });
  };
  const handlers: AgentChangeHandlers = {
    texts: {
      title: (count) => i18next.t("ai.agent.changes.title", { count }),
      change: i18next.t("ai.agent.changeTitle"),
      accept: i18next.t("ai.agent.changes.accept"),
      reject: i18next.t("ai.agent.changes.reject"),
      acceptAll: i18next.t("ai.agent.changes.acceptAll"),
      rejectAll: i18next.t("ai.agent.changes.rejectAll"),
      previous: i18next.t("ai.agent.changes.previous"),
      next: i18next.t("ai.agent.changes.next"),
    },
    changed(base, rejected) {
      unsent = { base, putBack: rejected || (unsent?.putBack ?? false) };
      clearTimeout(timer);
      timer = setTimeout(() => void send(), KEEP_PAUSE_MS);
    },
    rejectAll: () =>
      void send().then(() => putBackFiles([{ path, status: added ? "added" : "modified" }])),
  };
  const go = () => editor.showAgentChange();
  goers.set(path, go);
  const ask = async () => {
    const base = await request<{ text: string; added: boolean } | null>("aiAgent/changeBase", { path });
    // What the user did meanwhile is newer than the answer; sending it asks again.
    if (!live || base === undefined || unsent) return;
    added = base?.added ?? false;
    if ((base?.text ?? null) !== editor.agentBase()) editor.setAgentBase(base?.text ?? null, handlers);
    if (wanted.delete(path)) go();
  };
  void core()?.then((client) => {
    if (live) stop = client.subscribe("aiAgent/changed", () => void ask());
  });
  void ask();
  return () => {
    live = false;
    stop?.();
    if (goers.get(path) === go) goers.delete(path);
    if (unsent) void send();
  };
}
