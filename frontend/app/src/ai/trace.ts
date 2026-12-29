// What the agent's tasks were made of: the requests to the model, the calls and the agents they
// had at work, with when each was and what it took.

import { callsOf, lastOf, summary, type Step, type Tokens } from "./agentModel.ts";

export interface TraceRow {
  kind: "request" | "summary" | "call" | "sub";
  /** The model, the tool or the sub task. */
  name: string;
  detail: string;
  /** How far inside another row it is. */
  depth: number;
  from: number;
  /** None while it runs. */
  to?: number;
  usage?: Tokens;
  /** When the first token of a request came, in milliseconds after it began. */
  first?: number;
  failed: boolean;
}

/** One task of a session. */
export interface TraceTask {
  from: number;
  to?: number;
  rows: TraceRow[];
}

/** The tasks of `steps`, oldest first; those of before steps had a time are left out. */
export function traceOf(steps: readonly Step[]): TraceTask[] {
  const parts: Step[][] = [];
  for (const step of steps) {
    if (step.kind === "started") parts.push([]);
    parts[parts.length - 1]?.push(step);
  }
  return parts.map((part) => {
    const ended = part.find((step) => step.kind === "ended");
    const calls = callsOf(part).flatMap((state): TraceRow[] => {
      if (state.from === undefined) return [];
      const inside = part.flatMap((step) => (step.kind === "request" && step.id === state.call.id ? [requestRow(step, 2)] : []));
      const own: TraceRow = {
        kind: "call",
        name: state.call.name,
        detail: summary(state.call.name, state.call.input),
        depth: 0,
        from: state.from,
        ...(state.to === undefined ? {} : { to: state.to }),
        failed: state.outcome?.isError ?? false,
      };
      const subs = (state.subs ?? []).flatMap((sub, index): TraceRow[] => {
        if (!sub || sub.from === undefined) return [];
        const row: TraceRow = { kind: "sub", name: sub.title, detail: "", depth: 1, from: sub.from, ...(sub.to === undefined ? {} : { to: sub.to }), failed: sub.state === "failed" };
        const its = part.flatMap((step, i) => (step.kind === "request" && step.id === state.call.id && step.index === index ? [i] : []));
        return [row, ...its.map((i) => requestRow(part[i] as RequestStep, 2))];
      });
      return [own, ...(state.subs ? subs : inside)];
    });
    // Each call with what is inside it stays together, among the requests by when it began.
    const blocks: TraceRow[][] = part.flatMap((step) => (step.kind === "request" && step.id === undefined ? [[requestRow(step, 0)]] : []));
    for (const row of calls) {
      if (row.depth === 0) blocks.push([row]);
      else blocks[blocks.length - 1]?.push(row);
    }
    blocks.sort((a, b) => (a[0]?.from ?? 0) - (b[0]?.from ?? 0));
    return { from: part[0]?.at ?? 0, ...(ended?.at === undefined ? {} : { to: ended.at }), rows: blocks.flat() };
  });
}

type RequestStep = Extract<Step, { kind: "request" }>;

function requestRow(step: RequestStep, depth: number): TraceRow {
  const to = step.at ?? 0;
  return {
    kind: step.summary ? "summary" : "request",
    name: step.model,
    detail: step.failed ?? "",
    depth,
    from: to - step.ms,
    to,
    ...(step.usage ? { usage: step.usage } : {}),
    ...(step.first === undefined ? {} : { first: step.first }),
    failed: step.failed !== undefined,
  };
}

export interface Totals {
  requests: number;
  calls: number;
  /** The time some request of the agent itself was on its way, and that some call ran. */
  waited: number;
  worked: number;
  input: number;
  output: number;
}

export function totalsOf(task: TraceTask, now: number): Totals {
  const spent = (rows: TraceRow[]) => covered(rows.map((row) => [row.from, row.to ?? task.to ?? now]));
  const requests = task.rows.filter((row) => row.kind === "request" || row.kind === "summary");
  const calls = task.rows.filter((row) => row.kind === "call");
  const sum = (of: (usage: Tokens) => number) => requests.reduce((all, row) => all + (row.usage ? of(row.usage) : 0), 0);
  return {
    requests: requests.length,
    calls: calls.length,
    waited: spent(requests.filter((row) => row.depth === 0)),
    worked: spent(calls),
    input: sum((usage) => usage.input + usage.cacheRead + usage.cacheWrite),
    output: sum((usage) => usage.output),
  };
}

/** The time at least one of `spans` covers: calls that ran together count once. */
function covered(spans: [number, number][]): number {
  let all = 0;
  let end = -Infinity;
  for (const [from, to] of [...spans].sort((a, b) => a[0] - b[0])) {
    all += Math.max(0, to - Math.max(from, end));
    end = Math.max(end, to);
  }
  return all;
}

/** How full the model's context was with the last request, of what it takes. */
export function contextOf(steps: readonly Step[]): { used: number; size: number; compactAt: number } | null {
  const started = lastOf(steps, (step) => step.kind === "started");
  const last = lastOf(steps, (step) => step.kind === "request" && step.id === undefined && !step.summary && step.usage !== undefined);
  if (started?.kind !== "started" || last?.kind !== "request" || !last.usage) return null;
  const { input, output, cacheRead, cacheWrite } = last.usage;
  return { used: input + cacheRead + cacheWrite + output, size: started.context, compactAt: started.compactAt };
}

/** When the task that runs, or ran last, began. */
export function beganAt(steps: readonly Step[]): number | undefined {
  return lastOf(steps, (step) => step.kind === "started")?.at;
}
