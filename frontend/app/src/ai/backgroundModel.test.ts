import assert from "node:assert/strict";
import { test } from "node:test";

import { inOrder, stateOf, titleOf, type BackgroundTask } from "./backgroundModel.ts";

const task = (id: number, state: BackgroundTask["state"], finish?: string): BackgroundTask => ({ id, text: `\n  Task ${id}\nmore`, state, finish: finish ?? null });

test("a task is called by its first line", () => {
  assert.equal(titleOf(task(3, "running")), "Task 3");
  assert.equal(titleOf({ ...task(3, "running"), text: " " }), "");
});

test("tasks that still need someone come first", () => {
  const all = [task(4, "applied"), task(3, "finished"), task(2, "committed"), task(1, "running")];
  assert.deepEqual(inOrder(all).map((one) => one.id), [3, 1, 4, 2]);
});

test("how a task ended is told unless it went well", () => {
  assert.equal(stateOf(task(1, "finished", "done")), "finished");
  assert.equal(stateOf(task(1, "finished", "budget")), "budget");
  assert.equal(stateOf(task(1, "finished", "something new")), "finished");
  assert.equal(stateOf(task(1, "applied", "stopped")), "applied");
});
