import assert from "node:assert/strict";
import { test } from "node:test";

import { counts, durationText, failedIds, heights, rows, summary, upsertNode, type TestNode } from "./tests.ts";

function node(id: string, parent: string | null, kind: "suite" | "test", status: TestNode["status"]): TestNode {
  return { id, parent, name: id, kind, status, millis: null, message: null, trace: null, expected: null, actual: null, location: null };
}

const nodes = [
  node("engine", null, "suite", "passed"),
  node("A", "engine", "suite", "passed"),
  node("a1", "A", "test", "passed"),
  node("a2", "A", "test", "failed"),
  node("B", "engine", "suite", "running"),
  node("b1", "B", "test", "skipped"),
  node("b2", "B", "test", "running"),
];

test("a suite shows the worst of what it holds", () => {
  const shown = rows(nodes, new Set());
  assert.deepEqual(
    shown.map((r) => [r.node.id, r.depth, r.status]),
    [
      ["engine", 0, "failed"],
      ["A", 1, "failed"],
      ["a1", 2, "passed"],
      ["a2", 2, "failed"],
      ["B", 1, "running"],
      ["b1", 2, "skipped"],
      ["b2", 2, "running"],
    ],
  );
  assert.deepEqual(
    rows(nodes, new Set(["A"])).map((r) => r.node.id),
    ["engine", "A", "B", "b1", "b2"],
  );
});

test("a top suite holding one suite gives it its place", () => {
  const one = [node("engine", null, "suite", "passed"), node("A", "engine", "suite", "passed"), node("a1", "A", "test", "passed")];
  assert.deepEqual(
    rows(one, new Set()).map((r) => [r.node.id, r.depth]),
    [
      ["A", 0],
      ["a1", 1],
    ],
  );
});

test("counts, failures to run again, and durations", () => {
  assert.deepEqual(counts(nodes), { running: 1, passed: 1, failed: 1, skipped: 1, aborted: 0, total: 4 });
  assert.deepEqual(failedIds([...nodes, node("x", "B", "test", "aborted")]), ["a2", "x"]);
  const updated = upsertNode(nodes, { ...node("b2", "B", "test", "passed"), millis: 5 });
  assert.equal(updated.length, nodes.length);
  assert.equal(updated[6]?.status, "passed");
  assert.equal(upsertNode(nodes, node("new", "B", "test", "running")).length, nodes.length + 1);
  assert.equal(durationText(850), "850 ms");
  assert.equal(durationText(2400), "2.4 s");
  assert.equal(durationText(null), "");
});

test("the ends of a test come to how often it failed and its usual time", () => {
  const ends = [
    { ended: 1, passed: true, millis: 10 },
    { ended: 2, passed: false, millis: 4000 },
    { ended: 3, passed: true, millis: 30 },
    { ended: 4, passed: true, millis: 20 },
  ];
  assert.deepEqual(summary(ends), { total: 4, failed: 1, usual: 20 });
  assert.deepEqual(summary([{ ended: 1, passed: false, millis: null }]), { total: 1, failed: 1, usual: null });
  assert.equal(heights(ends)[1], 1);
  assert.ok(heights(ends).every((height) => height >= 0.3));
  assert.deepEqual(heights([{ ended: 1, passed: true, millis: 0 }]), [0.3]);
});
