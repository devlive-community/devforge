import assert from "node:assert/strict";
import { test } from "node:test";

import { appendLog, duration, newest, relist, summary, upsert, type TaskInfo } from "./model.ts";

const task = (id: number, state: TaskInfo["state"]["state"], progress: number | null = null): TaskInfo => ({
  id,
  spec: { title: "task.t", params: {}, plugin: "p", cancellable: true },
  state: state === "failed" ? { state, error: { code: "x" } } : state === "succeeded" ? { state, result: null } : { state },
  progress,
  step: null,
  createdMs: 0,
  startedMs: null,
  finishedMs: null,
  logCount: 0,
});

test("keeps tasks newest first and replaces changed ones", () => {
  let tasks = upsert([], task(1, "queued"));
  tasks = upsert(tasks, task(2, "running"));
  tasks = upsert(tasks, task(1, "running", 0.5));
  assert.deepEqual(
    tasks.map((t) => [t.id, t.state.state]),
    [
      [2, "running"],
      [1, "running"],
    ],
  );
});

test("sums up what still runs", () => {
  assert.deepEqual(summary([task(1, "succeeded")]), { active: 0, lead: null, progress: null });
  const both = summary([task(3, "queued"), task(2, "running", 0.8), task(1, "running", 0.2)]);
  assert.equal(both.active, 3);
  assert.equal(both.lead?.id, 1);
  assert.equal(both.progress, 0.5);
  assert.equal(summary([task(2, "running", 0.8), task(1, "running")]).progress, null);
  assert.equal(summary([task(4, "queued")]).lead?.id, 4);
});

test("writes durations briefly", () => {
  assert.equal(duration(4200), "4s");
  assert.equal(duration(65_000), "1m 05s");
  assert.equal(duration(7_380_000), "2h 03m");
});

test("adds log lines in order, once", () => {
  const line = (seq: number) => ({ seq, atMs: 0, level: "info" as const, text: String(seq) });
  assert.deepEqual(
    appendLog([line(0), line(2)], line(1)).map((l) => l.seq),
    [0, 1, 2],
  );
  assert.equal(appendLog([line(0)], line(0)).length, 1);
});

test("news that comes late does not bring a finished task back", () => {
  const done = { ...task(1, "succeeded"), revision: 3 };
  const late = { ...task(1, "running", 0.9), revision: 2 };
  assert.equal(upsert([done], late)[0]?.state.state, "succeeded");
  assert.equal(relist([done], [late])[0]?.state.state, "succeeded");
  assert.equal(upsert([late], done)[0]?.state.state, "succeeded");
});

test("keeps the newest line of a task whatever comes first", () => {
  const line = (seq: number) => ({ seq, atMs: 0, level: "info" as const, text: String(seq) });
  const running = newest(task(1, "running"), line(4));
  assert.equal(newest(running, line(3)).last?.seq, 4);
  assert.equal(upsert([running], { ...task(1, "running", 0.5), revision: 9, last: line(2) })[0]?.last?.seq, 4);
});
