// The window's view of background tasks: kept current from `tasks/changed` and `tasks/log`.

import { toast } from "@devforge/ui";
import { create } from "zustand";

import { core } from "../dfp.ts";
import { errorText } from "../errors.ts";
import { loadNamespaces } from "../i18n.ts";
import { appendLog, relist, upsert, type LogLine, type TaskInfo } from "./model.ts";

interface TasksStore {
  tasks: TaskInfo[];
  /** Log lines of the tasks whose log is shown, by task id. */
  logs: Record<number, LogLine[]>;
}

export const useTasks = create<TasksStore>()(() => ({ tasks: [], logs: {} }));

async function call<T>(method: string, params: unknown = null): Promise<T | undefined> {
  const client = await core();
  if (!client) return undefined;
  try {
    return await client.request<T>(method, params);
  } catch (reason) {
    toast({ title: errorText(reason), tone: "danger" });
    return undefined;
  }
}

/** Loads the messages of the plugins running `tasks`, which word their titles and steps. */
async function loadMessages(tasks: TaskInfo[]): Promise<void> {
  const client = await core();
  if (client && tasks.length > 0) await loadNamespaces(client, tasks.map((task) => task.spec.plugin));
}

let reloads = 0;

async function reload(): Promise<void> {
  const mine = ++reloads;
  const tasks = await call<TaskInfo[]>("tasks/list");
  if (!tasks || mine !== reloads) return;
  // The words first, but the list as it is known by then: news may come meanwhile.
  await loadMessages(tasks);
  if (mine !== reloads) return;
  const listed = new Set(tasks.map((task) => task.id));
  const last = Math.max(0, ...listed);
  useTasks.setState((state) => ({
    tasks: [...state.tasks.filter((task) => task.id > last), ...relist(state.tasks, tasks)],
  }));
}

/** Loads the tasks and follows their changes. */
export async function connectTasks(): Promise<void> {
  const client = await core();
  if (!client) return;
  client.subscribe("tasks/changed", (params) => {
    const task = (params as { task?: TaskInfo } | null)?.task;
    // Without a task, several changed at once (finished ones forgotten).
    if (task) void loadMessages([task]).finally(() => useTasks.setState((state) => ({ tasks: upsert(state.tasks, task) })));
    else void reload();
  });
  client.subscribe("tasks/log", (params) => {
    const { id, line } = params as { id: number; line: LogLine };
    useTasks.setState((state) => {
      const shown = state.logs[id];
      return shown ? { logs: { ...state.logs, [id]: appendLog(shown, line) } } : {};
    });
  });
  await reload();
}

export const cancelTask = (id: number) => void call("tasks/cancel", { id });

/** Starts failed task `id` again: its plugin starts a new one. */
export async function retryTask(id: number): Promise<void> {
  await call("tasks/retry", { id });
  await reload();
}

export async function clearFinished(): Promise<void> {
  await call("tasks/clear");
  await reload();
}

/** Shows the log of task `id`, following new lines from now on. */
export async function showLog(id: number): Promise<void> {
  useTasks.setState((state) => ({ logs: { ...state.logs, [id]: state.logs[id] ?? [] } }));
  const lines = await call<LogLine[]>("tasks/logs", { id, from: 0 });
  if (!lines) return;
  useTasks.setState((state) => ({
    logs: { ...state.logs, [id]: lines.reduce(appendLog, state.logs[id] ?? []) },
  }));
}

export function hideLog(id: number): void {
  useTasks.setState((state) => {
    const logs = { ...state.logs };
    delete logs[id];
    return { logs };
  });
}
