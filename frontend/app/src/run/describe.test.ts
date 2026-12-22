import assert from "node:assert/strict";
import { test } from "node:test";

import { describeRun } from "./describe.ts";
import { EMPTY_OUTPUT, append, type Execution } from "./model.ts";
import type { TestNode } from "./tests.ts";

const execution: Execution = { id: 1, name: "Demo", type: "t", started: 0, state: "exited", exitCode: 1, signal: null, error: null, stopped: false };
const node = (id: string, more: Partial<TestNode>): TestNode => ({
  ...{ id, parent: null, name: id, kind: "test", status: "passed", millis: 1, message: null, trace: null, expected: null, actual: null, location: null },
  ...more,
});

test("a run is told by its end, its failed tests and its output without colors", () => {
  const output = append(EMPTY_OUTPUT, "stdout", "\u001b[31mred\u001b[0m\n");
  const tests = [node("ok", {}), node("adds", { status: "failed", message: "wrong", expected: "2", actual: "3", trace: "at A.java:4" })];
  assert.equal(
    describeRun(execution, output, tests),
    "Demo: exit code 1\n\nTests: 2, passed 1, failed 1, skipped 0\n\nFAILED adds: wrong\nexpected: 2\nactual: 3\nat A.java:4\n\nOutput:\nred\n",
  );
  assert.equal(describeRun({ ...execution, state: "running" }, undefined, undefined), "Demo: still running");
});

test("of a long output its end is told", () => {
  const told = describeRun(execution, append(EMPTY_OUTPUT, "stdout", `start${"x".repeat(20_000)}end`), undefined);
  assert.ok(told.includes("Output (its end)") && told.endsWith("end") && !told.includes("start"));
});
