// Tasks the agent works on in the background, as a plugin tells of them (`aiAgent/background`).

export type BackgroundState = "preparing" | "running" | "finished" | "applied" | "committed";

export interface BackgroundTask {
  id: number;
  text: string;
  state: BackgroundState;
  session?: number | null;
  /** How the agent ended: `done`, `stopped`, `budget`, `refused`, `truncated`, `failed`. */
  finish?: string | null;
  error?: string | null;
  branch?: string;
}

export interface BackgroundChange {
  path: string;
  status: string;
}

/** The first line of a task that says something. */
export function titleOf(task: BackgroundTask): string {
  return task.text.split("\n").find((line) => line.trim())?.trim() ?? "";
}

/** Whether nothing is left to do for `task`. */
export function settled(task: BackgroundTask): boolean {
  return task.state === "applied" || task.state === "committed";
}

/** Those still to be waited for or looked at first, each group in the order given. */
export function inOrder(tasks: readonly BackgroundTask[]): BackgroundTask[] {
  return [...tasks.filter((task) => !settled(task)), ...tasks.filter(settled)];
}

const FINISHES = ["stopped", "refused", "truncated", "budget", "failed"] as const;

/** The words (`ai.agent.background.state.*`) for where `task` stands; `waiting` are the sessions with a call to approve. */
export function stateOf(task: BackgroundTask, waiting: readonly number[] = []): BackgroundState | "waiting" | (typeof FINISHES)[number] {
  if (task.state === "running" && task.session && waiting.includes(task.session)) return "waiting";
  return (task.state === "finished" && FINISHES.find((finish) => finish === task.finish)) || task.state;
}

const CHANGING = ["edit", "auto"];

/**
 * Whether a new task in `mode` would change the project while another session does so already:
 * it then works in a copy of its own. `running` are the sessions at work, `tasks` those that
 * have a copy.
 */
export function needsOwnCopy(
  mode: string,
  running: readonly number[],
  sessions: readonly { id: number; mode: string }[],
  tasks: readonly BackgroundTask[],
): boolean {
  if (!CHANGING.includes(mode)) return false;
  return running.some((id) => {
    if (tasks.some((task) => task.session === id)) return false;
    // One just started is not listed yet.
    const session = sessions.find((one) => one.id === id);
    return !session || CHANGING.includes(session.mode);
  });
}
