import assert from "node:assert/strict";
import { test } from "node:test";

import { callsOf, summarizing, type Step } from "./agentModel.ts";
import { beganAt, contextOf, totalsOf, traceOf } from "./trace.ts";

const usage = (input: number, output: number) => ({ input, output, cacheRead: 100, cacheWrite: 0 });
const call = (id: string, name: string) => ({ id, name, input: { path: `${id}.txt` }, risk: "read" as const });
const outcome = { content: "", isError: false };

const steps: Step[] = [
  { kind: "said", text: "from before steps had a time" },
  { kind: "started", model: "m", context: 1000, compactAt: 750, at: 1000 },
  { kind: "request", model: "m", ms: 500, usage: usage(10, 5), at: 1500 },
  { kind: "call", call: call("a", "read_file"), decision: "allow", at: 1500 },
  { kind: "call", call: call("b", "investigate"), decision: "ask", at: 1500 },
  { kind: "answered", id: "b", answer: { answer: "approve" }, at: 1700 },
  { kind: "sub", id: "b", index: 0, title: "Look", state: "running", at: 1700 },
  { kind: "request", model: "m", ms: 200, usage: usage(20, 5), id: "b", index: 0, at: 1950 },
  { kind: "result", id: "a", outcome, at: 1900 },
  { kind: "sub", id: "b", index: 0, title: "Look", state: "done", at: 2000 },
  { kind: "result", id: "b", outcome, at: 2100 },
  { kind: "request", model: "m", ms: 400, usage: usage(300, 50), at: 2500 },
  { kind: "ended", finish: "done", at: 2600 },
];

test("a task is told with its requests, calls and agents in the order they began", () => {
  const [task, ...more] = traceOf(steps);
  assert.equal(more.length, 0);
  assert.ok(task);
  assert.deepEqual([task.from, task.to], [1000, 2600]);
  assert.deepEqual(
    task.rows.map((row) => [row.kind, row.depth, row.from, row.to]),
    [
      ["request", 0, 1000, 1500],
      ["call", 0, 1500, 1900],
      ["call", 0, 1700, 2100],
      ["sub", 1, 1700, 2000],
      ["request", 2, 1750, 1950],
      ["request", 0, 2100, 2500],
    ],
  );
  // Both calls ran together for a while, which counts once.
  assert.deepEqual(totalsOf(task, 0), { requests: 3, calls: 2, waited: 900, worked: 600, input: 630, output: 60 });
});

test("the context is as full as the agent's own last request made it", () => {
  assert.deepEqual(contextOf(steps), { used: 450, size: 1000, compactAt: 750 });
  assert.deepEqual(contextOf(steps.slice(0, 2)), null);
  assert.equal(beganAt(steps), 1000);
  assert.equal(beganAt([]), undefined);
});

test("a call counts from when it was approved", () => {
  const [, asked] = callsOf(steps);
  assert.deepEqual([asked?.from, asked?.to, asked?.subs?.[0]?.from, asked?.subs?.[0]?.to], [1700, 2100, 1700, 2000]);
});

test("the request for a summary does not end the summarizing", () => {
  const asked: Step[] = [{ kind: "compacting" }, { kind: "request", model: "m", ms: 1, summary: true }];
  assert.equal(summarizing(asked), true);
  assert.equal(summarizing([...asked, { kind: "compacted", ok: true }]), false);
});
