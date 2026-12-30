// Background tasks as the core reports them (crates/app/devforge-desktop/src/tasks.rs) and what
// the panel works out from them; kept free of page APIs so it can be tested.

import type { DfpError } from "@devforge/protocol";

export type TaskState =
  | { state: "queued" }
  | { state: "running" }
  | { state: "succeeded"; result: unknown }
  | { state: "failed"; error: DfpError }
  | { state: "cancelled" };

export interface TaskInfo {
  id: number;
  spec: {
    /** A text key of the task's plugin. */
    title: string;
    params: Record<string, unknown>;
    plugin: string;
    cancellable: boolean;
    /** Whether it can be started again once it failed. */
    retryable?: boolean;
  };
  state: TaskState;
  /** 0–1, null while unknown. */
  progress: number | null;
  /** A text key of the task's plugin. */
  step: string | null;
  createdMs: number;
  startedMs: number | null;
  finishedMs: number | null;
  logCount: number;
  /** The newest line of its log. */
  last?: LogLine;
  /** Counts its changes. */
  revision?: number;
}

export interface LogLine {
  seq: number;
  atMs: number;
  level: "debug" | "info" | "warn" | "error";
  text: string;
  /** Set for a line in the user's language: `text` is then a text key, of `plugin` or the task's own. */
  message?: { plugin?: string; params: Record<string, unknown> };
}

export function isActive(task: TaskInfo): boolean {
  return task.state.state === "queued" || task.state.state === "running";
}

/** `tasks` with `task` added or replaced, newest first; news older than what is known changes nothing. */
export function upsert(tasks: readonly TaskInfo[], task: TaskInfo): TaskInfo[] {
  const known = tasks.find((other) => other.id === task.id);
  if (known && (known.revision ?? 0) > (task.revision ?? 0)) return [...tasks];
  return [newest(task, known?.last), ...tasks.filter((other) => other.id !== task.id)].sort((a, b) => b.id - a.id);
}

/** `task` with `line` as its newest, unless it knows a newer one. */
export function newest(task: TaskInfo, line: LogLine | undefined): TaskInfo {
  return line && line.seq > (task.last?.seq ?? -1) ? { ...task, last: line } : task;
}

/** The tasks `listed` by the core, in the newer state where a notice came before the list. */
export function relist(known: readonly TaskInfo[], listed: readonly TaskInfo[]): TaskInfo[] {
  return listed.map((task) => {
    const other = known.find((one) => one.id === task.id);
    return other && (other.revision ?? 0) > (task.revision ?? 0) ? other : newest(task, other?.last);
  });
}

/** What the status bar shows: the tasks still to finish, the oldest running one, and how far they got together. */
export function summary(tasks: readonly TaskInfo[]): { active: number; lead: TaskInfo | null; progress: number | null } {
  const active = tasks.filter(isActive);
  const lead = [...active].sort((a, b) => a.id - b.id).find((task) => task.state.state === "running") ?? active[active.length - 1] ?? null;
  const running = active.filter((task) => task.state.state === "running");
  const known = running.every((task) => task.progress !== null) && running.length > 0;
  const progress = known ? running.reduce((sum, task) => sum + (task.progress ?? 0), 0) / running.length : null;
  return { active: active.length, lead, progress };
}

/** A duration as `4s`, `1m 05s` or `2h 03m`. */
export function duration(ms: number): string {
  const seconds = Math.max(0, Math.floor(ms / 1000));
  if (seconds < 60) return `${seconds}s`;
  const minutes = Math.floor(seconds / 60);
  if (minutes < 60) return `${minutes}m ${String(seconds % 60).padStart(2, "0")}s`;
  return `${Math.floor(minutes / 60)}h ${String(minutes % 60).padStart(2, "0")}m`;
}

/** `lines` with `line` added in order; a line already there is not added twice. */
export function appendLog(lines: readonly LogLine[], line: LogLine): LogLine[] {
  if (lines.some((other) => other.seq === line.seq)) return [...lines];
  return [...lines, line].sort((a, b) => a.seq - b.seq);
}
