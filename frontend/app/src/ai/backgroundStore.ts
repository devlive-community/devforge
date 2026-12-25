// The background tasks of the window's project: started from the agent's composer, each with an
// agent session of its own that opens like any other.

import { toast } from "@devforge/ui";
import { RequestFailed } from "@devforge/protocol";
import i18next from "i18next";
import { create } from "zustand";

import { showDiff } from "../diff/store.ts";
import { core } from "../dfp.ts";
import { errorText, pluginErrorMessage } from "../errors.ts";
import { loadNamespaces } from "../i18n.ts";
import { inOrder, type BackgroundChange, type BackgroundTask } from "./backgroundModel.ts";
import { contextOf } from "./context.ts";
import { call, mentionKinds, workspace } from "./store.ts";

interface BackgroundStore {
  /** The plugin carrying tasks out; null when none does. */
  plugin: string | null;
  /** Whether this project can have background tasks (it is in a Git repository). */
  available: boolean;
  tasks: BackgroundTask[];
}

export const useBackground = create<BackgroundStore>()(() => ({ plugin: null, available: false, tasks: [] }));

function tell(reason: unknown): void {
  const { plugin } = useBackground.getState();
  const text = plugin && reason instanceof RequestFailed ? pluginErrorMessage(plugin, reason.error) : errorText(reason);
  toast({ title: text, tone: "danger" });
}

export async function refreshBackground(): Promise<void> {
  try {
    const answer = await call<BackgroundStore | null>("aiAgent/background", { workspace: workspace() });
    const client = await core();
    if (answer?.plugin && client) await loadNamespaces(client, [answer.plugin]);
    useBackground.setState(answer ? { ...answer, tasks: inOrder(answer.tasks) } : { plugin: null, available: false, tasks: [] });
  } catch (reason) {
    tell(reason);
  }
}

let subscribed = false;

/** Loads the tasks and follows them; `onChange` hears of each change once they are loaded. */
export async function loadBackground(onChange: () => void): Promise<void> {
  const client = await core();
  if (!client) return;
  if (!subscribed) {
    subscribed = true;
    client.subscribe("pluginBackend/event", (params) => {
      const { plugin, topic } = params as { plugin: string; topic: string };
      if (topic === "changed" && plugin === useBackground.getState().plugin) void refreshBackground().then(onChange);
    });
  }
  await refreshBackground();
}

/** Starts `text` as a background task; the task, or null when it could not be started. */
export async function startInBackground(text: string, pictures: number): Promise<BackgroundTask | null> {
  const context = contextOf(text, await mentionKinds());
  if (!context) return null;
  // It works from the project's files alone: what only this window has cannot go along.
  if (pictures > 0 || context.items.length > 0) {
    toast({ title: i18next.t("ai.agent.background.onlyText"), tone: "warning" });
    return null;
  }
  try {
    const { task } = await call<{ task: BackgroundTask }>("aiAgent/backgroundStart", { workspace: workspace(), text });
    await refreshBackground();
    return task;
  } catch (reason) {
    tell(reason);
    return null;
  }
}

/** Does `act` with task `id`; undefined when it failed, which was told. */
export async function actOn<T = null>(id: number, act: string, path?: string): Promise<T | undefined> {
  try {
    return await call<T>("aiAgent/backgroundAct", { workspace: workspace(), id, act, path });
  } catch (reason) {
    tell(reason);
    return undefined;
  }
}

export async function changesOf(id: number): Promise<BackgroundChange[]> {
  return (await actOn<{ changes: BackgroundChange[] }>(id, "changes"))?.changes ?? [];
}

/** Shows file `path` of task `id` beside what the task started from. */
export async function compare(id: number, path: string): Promise<void> {
  const sides = await actOn<{ left: string; right: string }>(id, "file", path);
  if (!sides) return;
  showDiff({
    title: path,
    left: { title: i18next.t("ai.agent.background.before"), text: sides.left },
    right: { title: i18next.t("ai.agent.background.after"), text: sides.right },
  });
}
