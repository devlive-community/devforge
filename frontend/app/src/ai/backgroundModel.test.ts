import assert from "node:assert/strict";
import { test } from "node:test";

import { inOrder, needsOwnCopy, stateOf, titleOf, type BackgroundTask } from "./backgroundModel.ts";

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

test("a task whose session has a call to approve waits", () => {
  const running = { ...task(1, "running"), session: 7 };
  assert.equal(stateOf(running, [7]), "waiting");
  assert.equal(stateOf(running, [8]), "running");
  assert.equal(stateOf({ ...running, state: "finished" }, [7]), "finished");
});

test("a task gets a copy of its own while another one changes the project", () => {
  const sessions = [{ id: 1, mode: "edit" }, { id: 2, mode: "ask" }];
  const apart = [{ ...task(1, "running"), session: 3 }];
  assert.ok(needsOwnCopy("auto", [1], sessions, []));
  assert.ok(needsOwnCopy("edit", [9], sessions, []), "one not listed yet");
  assert.ok(!needsOwnCopy("edit", [], sessions, []));
  assert.ok(!needsOwnCopy("edit", [2], sessions, []), "it only reads");
  assert.ok(!needsOwnCopy("plan", [1], sessions, []), "this one only reads");
  assert.ok(!needsOwnCopy("edit", [3], sessions, apart), "that one has a copy already");
});
