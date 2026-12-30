// The agent view's pure parts: the steps a run reports (crates/ai/devforge-ai/src/agent.rs)
// folded into calls, and what a call is about in a few words.

import type { Block } from "./model.ts";
import { asksLimit } from "./spending.ts";

export type Risk = "read" | "edit" | "execute" | "network";
export type Decision = "allow" | "ask" | "deny";

export interface Call {
  id: string;
  name: string;
  input: unknown;
  risk: Risk;
}

export interface Outcome {
  content: string;
  isError?: boolean;
  pictures?: { mediaType: string; data: string }[];
}

export type Answer = { answer: "approve" } | { answer: "deny"; reason?: string } | { answer: "reply"; answers: string[][] };

/** One of the agents a call has at work, and the tool it used last. */
export interface Sub {
  title: string;
  state: "running" | "done" | "failed";
  doing?: string;
  from?: number;
  to?: number;
}

/** How one of the user's own commands (`ai.hooks`) went. */
/** How the command that has to succeed before the task is done went (`ai_goal.rs`). */
export interface GoalRun {
  command: string;
  state: "running" | "met" | "failed" | "unchanged" | "given-up" | "stopped";
  /** How often it ran, and how often it may. */
  round: number;
  rounds: number;
}

export interface HookRun {
  command: string;
  state: "running" | "done" | "failed" | "stopped";
}

export interface Tokens {
  input: number;
  output: number;
  cacheRead: number;
  cacheWrite: number;
}

/** A request to the model; `id` and `index` when it was one of the agents of a call. */
export interface ModelRequest {
  provider?: string;
  model: string;
  ms: number;
  /** When its first token came, in milliseconds after it began; requests of before have none. */
  first?: number;
  usage?: Tokens;
  failed?: string;
  summary?: boolean;
  id?: string;
  index?: number;
}

/** What happened, and when (`at`, in milliseconds; sessions of before have none). */
export type Step = { at?: number } & StepKind;

type StepKind =
  | { kind: "started"; model: string; context: number; compactAt: number }
  | { kind: "ended"; finish: string }
  | ({ kind: "request" } & ModelRequest)
  | { kind: "call"; call: Call; decision: Decision; of?: Of }
  | { kind: "answered"; id: string; answer: Answer }
  | { kind: "result"; id: string; outcome: Outcome }
  | { kind: "said"; text: string }
  | ({ kind: "sub"; id: string; index: number } & Sub)
  | ({ kind: "hook" } & HookRun)
  | ({ kind: "goal" } & GoalRun)
  | ({ kind: "held"; id: string } & Held)
  | { kind: "wrapUp" }
  | { kind: "compacting" }
  | { kind: "compacted"; ok: boolean };

/** Why a check of the user's (`ai.hooks`) blocked a call or had them asked about it. */
export interface Held {
  command: string;
  blocked: boolean;
  reason: string;
}

/** Which agent of a call made a call of its own: the call, and the agent's place and title. */
export interface Of {
  id: string;
  index: number;
  title: string;
}

/** A call as far as it went. */
export interface CallState {
  call: Call;
  decision: Decision;
  answer?: Answer;
  outcome?: Outcome;
  held?: Held;
  /** The agents it has at work, when it has any. */
  subs?: Sub[];
  /** The changes those made or want to make. */
  theirs?: CallState[];
  /** The agent that made it, when it was not the one the user talks to. */
  by?: Of;
  /** When it began (once the user approved it) and ended. */
  from?: number;
  to?: number;
}

const timed = (name: "from" | "to", at: number | undefined) => (at === undefined ? {} : { [name]: at });

/** The calls of `steps`, in order, each with what became of it. */
export function callsOf(steps: readonly Step[]): CallState[] {
  const calls: CallState[] = [];
  const all = new Map<string, CallState>();
  const find = (id: string) => all.get(id);
  // Told before the call is.
  const held = new Map(steps.flatMap((step) => (step.kind === "held" ? [[step.id, { command: step.command, blocked: step.blocked, reason: step.reason }]] : [])));
  for (const step of steps) {
    if (step.kind === "call") {
      const why = held.get(step.call.id);
      const state: CallState = { call: step.call, decision: step.decision, ...(why ? { held: why } : {}), ...(step.of ? { by: step.of } : {}), ...timed("from", step.at) };
      all.set(step.call.id, state);
      const asking = step.of && find(step.of.id);
      if (asking) (asking.theirs ??= []).push(state);
      else calls.push(state);
    }
    else if (step.kind === "answered") {
      const found = find(step.id);
      if (found) Object.assign(found, { answer: step.answer }, timed("from", step.at));
    } else if (step.kind === "result") {
      const found = find(step.id);
      if (found) Object.assign(found, { outcome: step.outcome }, timed("to", step.at));
    } else if (step.kind === "sub") {
      const found = find(step.id);
      const { title, state, doing } = step;
      if (!found) continue;
      const subs = (found.subs ??= []);
      subs[step.index] = {
        title,
        state,
        ...(doing ? { doing } : {}),
        ...timed("from", subs[step.index]?.from ?? step.at),
        ...(state === "running" ? {} : timed("to", step.at)),
      };
    }
  }
  return calls;
}

/** A step of the agent's task, as it says. */
export interface TaskItem {
  title: string;
  status: "pending" | "active" | "done";
}

const TASK_LIST = "update_tasks";

/**
 * The tool a saved call is one of, and what it was given: one looked up first is called through
 * another (crates/ai/devforge-ai/src/on_demand.rs).
 */
export function meantBy(block: { name: string; input: unknown }): { name: string; input: unknown } {
  const { name, input } = (block.input ?? {}) as { name?: unknown; input?: unknown };
  return block.name === "use_tool" && typeof name === "string" ? { name, input: input ?? {} } : { name: block.name, input: block.input };
}

/** Whether a call only keeps the list of steps, which is shown by itself. */
export function keepsTasks(name: string): boolean {
  return name === TASK_LIST;
}

/** The list of steps the agent gave last; none when it keeps none. */
export function tasksOf(steps: readonly Step[]): TaskItem[] {
  const last = callsOf(steps)
    .reverse()
    .find((state) => state.call.name === TASK_LIST && state.outcome && !state.outcome.isError);
  const tasks = (last?.call.input as { tasks?: TaskItem[] } | undefined)?.tasks;
  return Array.isArray(tasks) ? tasks : [];
}

/** What a run going on shows after the saved messages: its calls and what the user added. */
export type Trail = { kind: "call"; state: CallState } | { kind: "said"; text: string };

/** The trail of `steps`, without what the saved messages (`calls`, `texts`) hold. */
export function trailOf(steps: readonly Step[], calls: ReadonlySet<string>, texts: ReadonlySet<string>): Trail[] {
  const states = new Map(callsOf(steps).map((state) => [state.call.id, state]));
  return steps.flatMap((step): Trail[] => {
    if (step.kind === "said") return texts.has(step.text) ? [] : [{ kind: "said", text: step.text }];
    const state = step.kind === "call" && !calls.has(step.call.id) ? states.get(step.call.id) : undefined;
    // Only a question while it is open: it is no part of the conversation.
    if (state && asksLimit(state.call.name) && state.answer) return [];
    return state && !keepsTasks(state.call.name) ? [{ kind: "call", state }] : [];
  });
}

/**
 * Whether a call never ran, as the task was stopped or its budget spent (the outcomes
 * crates/ai/devforge-ai/src/agent.rs gives then): that is no failure of the call.
 */
export function notRun(outcome: Outcome | undefined): boolean {
  return Boolean(outcome?.isError && outcome.content.startsWith("Not run: "));
}

/** Whether the user stopped a call while it ran: that is no failure of the call either. */
export function interrupted(outcome: Outcome | undefined): boolean {
  return Boolean(outcome?.isError && outcome.content.startsWith("Stopped by the user while it ran."));
}

/** How the task's own command went last. */
export function goalOf(steps: readonly Step[]): GoalRun | undefined {
  return steps.flatMap((step) => (step.kind === "goal" ? [step] : [])).at(-1);
}

/** How each of the user's commands went last, in the order they first ran. */
export function hooksOf(steps: readonly Step[]): HookRun[] {
  const last = new Map<string, HookRun>();
  for (const step of steps) if (step.kind === "hook") last.set(step.command, { command: step.command, state: step.state });
  return [...last.values()];
}

/** The sub-agent whose change the call `id` is, as crates/app/devforge-desktop/src/ai_subagents.rs names it. */
export function subOf(id: string): { call: string; index: number } | null {
  const found = /^(.+)~(\d+)~[^~]*$/.exec(id);
  return found?.[1] ? { call: found[1], index: Number(found[2]) } : null;
}

/** The calls waiting for the user. */
export function waitingOf(calls: readonly CallState[]): CallState[] {
  return calls.flatMap((c) => [c, ...(c.theirs ?? [])]).filter((c) => c.decision === "ask" && !c.answer && !c.outcome);
}

function field(input: unknown, name: string): string | undefined {
  if (input && typeof input === "object" && name in input) {
    const value = (input as Record<string, unknown>)[name];
    return typeof value === "string" ? value : undefined;
  }
  return undefined;
}

/** What a call is about, in a few words: its path, command, pattern, query or name in the code. */
export function summary(name: string, input: unknown): string {
  if (name === "move_file") {
    const from = field(input, "from");
    const to = field(input, "to");
    return from && to ? `${from} → ${to}` : "";
  }
  const symbol = field(input, "symbol");
  if (symbol !== undefined) {
    const words = [field(input, "action") ?? field(input, "direction") ?? "", symbol].filter(Boolean).join(" ");
    const to = field(input, "newName") ?? field(input, "folder");
    return `${words}${to ? ` → ${to}` : ""} (${field(input, "path") ?? ""})`;
  }
  const path = field(input, "path") ?? "";
  if (name === "extract_code") return `${field(input, "into") ?? ""} ${field(input, "name") ?? ""} (${path})`;
  if (name === "fix_problem") return [path, field(input, "fix")].filter(Boolean).join(" › ");
  if (name === "run_tests") return [field(input, "path"), field(input, "test")].filter(Boolean).join(" › ");
  for (const key of ["command", "path", "pattern", "query", "url", "name"]) {
    const value = field(input, key);
    if (value !== undefined) return value;
  }
  return "";
}

/** The text of an edit_file call, as the text before and after, when it is one. */
export function editOf(call: Call): { before: string; after: string } | null {
  if (call.name !== "edit_file") return null;
  const before = field(call.input, "oldText");
  const after = field(call.input, "newText");
  return before === undefined || after === undefined ? null : { before, after };
}

const SAID_BY_LINE = new Set(["terminal_command", "delete_file", "move_file"]);

/**
 * What a call would do beyond its line (`summary`), for the user to read before approving it: a
 * new file's text, or all a plugin's tool is given. Null when the line or the comparison of an
 * edit says it all.
 */
export function detailOf(call: Call): string | null {
  if (editOf(call) || SAID_BY_LINE.has(call.name)) return null;
  if (call.name === "create_file") return field(call.input, "text") ?? null;
  const given = call.input;
  if (given === null || typeof given !== "object" || Object.keys(given).length === 0) return null;
  return Object.entries(given)
    .map(([name, value]) => `${name}:${told(value)}`)
    .join("\n");
}

/** `value` as it is read: several lines go below its name, set in, so none of them can pass for a name. */
function told(value: unknown): string {
  // Things alike, such as steps to take: a line each.
  const flat = (item: unknown) => item !== null && typeof item === "object" && Object.values(item).every((part) => part === null || typeof part !== "object");
  if (Array.isArray(value) && value.length > 0 && value.every(flat)) {
    const lines = value.map((item) => Object.entries(item as object).map(([name, part]) => `${name}: ${JSON.stringify(part)}`));
    return `\n${lines.map((parts) => `  - ${parts.join(", ")}`).join("\n")}`;
  }
  const simple = Array.isArray(value) && value.every((item) => typeof item === "string" && !item.includes("\n"));
  const text = simple ? value.map((item) => `- ${item}`).join("\n") : typeof value === "string" ? value : JSON.stringify(value, null, 2);
  return simple || /[\n\r]/.test(text) ? `\n${text.trimEnd().replace(/^/gm, "  ")}` : ` ${text}`;
}

/** The results of a conversation's tool calls, by call. */
export function resultsOf(messages: readonly { content: Block[] }[]): Map<string, Outcome> {
  const results = new Map<string, Outcome>();
  for (const message of messages) {
    for (const block of message.content) {
      if (block.type === "toolResult") {
        results.set(block.toolUseId, { content: block.content, isError: block.isError ?? false, ...(block.pictures && { pictures: block.pictures }) });
      }
    }
  }
  return results;
}

/** Whether a user message holds only tool results (and notes), not a task of the user's. */
export function onlyResults(content: readonly Block[]): boolean {
  return content.some((b) => b.type === "toolResult") && !content.some((b) => b.type === "text" && !isNote(b.text) && !isContext(b.text));
}

/** A command or skill of the project, called with a slash (`aiAgent/commands`). */
export interface SlashEntry {
  name: string;
  description: string;
  kind: "skill" | "command" | "agent" | "builtin" | "prompt";
  /** What a prompt of an MCP server takes. */
  arguments?: string;
}

/** The entries whose name begins as `text` does, while it is nothing but a slash and a name. */
export function slashMatches(text: string, entries: readonly SlashEntry[]): SlashEntry[] {
  const typed = /^\/(\S*)$/.exec(text)?.[1]?.toLowerCase();
  if (typed === undefined) return [];
  // A prompt is `server:name`: it is found by either.
  return entries.filter(({ name }) => name.toLowerCase().startsWith(typed) || name.toLowerCase().split(":")[1]?.startsWith(typed));
}

/** Whether `text` went along for the model only: pieces of context, the project's rules. */
export function isContext(text: string): boolean {
  return text.startsWith("<context ") || text.startsWith("<instructions ");
}

/** Whether `text` is the summary that took the place of the messages before it. */
export function isSummary(text: string): boolean {
  return text.startsWith("The conversation so far was replaced by this summary of it.");
}

/** The last of `steps` that is `wanted`. */
export function lastOf(steps: readonly Step[], wanted: (step: Step) => boolean): Step | undefined {
  for (let i = steps.length - 1; i >= 0; i--) {
    const step = steps[i];
    if (step && wanted(step)) return step;
  }
  return undefined;
}

/** Whether the run is summarizing its conversation: the last its steps tell of. */
export function summarizing(steps: readonly Step[]): boolean {
  return lastOf(steps, (step) => step.kind !== "request")?.kind === "compacting";
}

// How crates/app/devforge-desktop/src/ai_hooks.rs starts it.
const HOOK_FAILED = "A command the user has run after your work failed.";
// How crates/app/devforge-desktop/src/ai_goal.rs does.
const GOAL_FAILED = "The task is not done yet: the user wants this command to succeed first.";

/** The failed commands and what they said, of a note that tells the agent; null for other notes. */
export function failedHooks(note: string): string | null {
  return note.startsWith(HOOK_FAILED) || note.startsWith(GOAL_FAILED) ? note.slice(note.indexOf("\n") + 1) : null;
}

/** Text the platform adds to a user message: the budget's wrap-up, a rollback's note, a failed command's output. */
export function isNote(text: string): boolean {
  return text.startsWith("The budget of this task") || text.startsWith("The user took back") || failedHooks(text) !== null;
}

export type Mode = "ask" | "plan" | "edit" | "auto";

export interface ModeInfo {
  mode: Mode;
  available: boolean;
  /** The plugin's policy deciding the mode's calls; only `auto` needs one. */
  policy?: { plugin: string; title: string } | null;
}

/**
 * The modes to list: those available, those only the settings keep off, and `auto` too where
 * a plugin would decide it but cannot work (`stuck`).
 */
export function modesListed(modes: readonly ModeInfo[], stuck = false): ModeInfo[] {
  return modes.filter((m) => m.available || m.mode !== "auto" || Boolean(m.policy) || stuck);
}

/** The mode to work in: the one `wanted` once available, else `current`, else the furthest. */
export function modeAmong(modes: readonly ModeInfo[], wanted: Mode | null, current: Mode): Mode {
  const available = modes.filter((m) => m.available).map((m) => m.mode);
  if (wanted && available.includes(wanted)) return wanted;
  return available.includes(current) ? current : (available[available.length - 1] ?? "ask");
}

/** `path` as seen from the folder `root`, with `/`. */
export function relativeTo(root: string | null, path: string): string {
  const [folder, file] = [root?.replace(/\\/g, "/").replace(/\/$/, ""), path.replace(/\\/g, "/")];
  return folder && file.startsWith(`${folder}/`) ? file.slice(folder.length + 1) : file;
}

const ON_A_FILE = new Set([
  "read_file",
  "edit_file",
  "create_file",
  "get_diagnostics",
  "find_usages",
  "find_declaration",
  "show_hierarchy",
  "run_tests",
]);

/** The file a call is about, from the project's folder, and the text it put there. */
export function placeOf(call: Call): { path: string; text?: string } | null {
  const path = field(call.input, "path");
  if (!path || !ON_A_FILE.has(call.name)) return null;
  const text = call.name === "edit_file" ? field(call.input, "newText") : undefined;
  return text ? { path, text } : { path };
}

/** What the user is told of while they look at something else. */
export type NoticeKind = "done" | "failed" | "waiting";

/** What an ended run is told as; one the user stopped is no news. */
export function endedAs(finish: string, error: unknown): NoticeKind | null {
  if (error) return "failed";
  if (finish === "stopped") return null;
  return finish === "done" ? "done" : "failed";
}
