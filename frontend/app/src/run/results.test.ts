import assert from "node:assert/strict";
import { test } from "node:test";

import { lastResults, locationKey } from "./results.ts";
import type { TestNode } from "./tests.ts";

function node(id: string, parent: string | null, status: TestNode["status"], location: unknown): TestNode {
  const kind = parent === null ? "suite" : "test";
  return { id, parent, name: id, kind, status, millis: null, message: null, trace: null, expected: null, actual: null, location };
}

const type = { class: "demo.CartTest" };
const adds = { class: "demo.CartTest", method: "adds" };
const drops = { class: "demo.CartTest", method: "drops" };

test("the order of a location's keys says nothing", () => {
  assert.equal(locationKey({ method: "adds", class: "demo.CartTest" }), locationKey(adds));
  assert.notEqual(locationKey(type), locationKey(adds));
});

test("the latest run of each test stands, and a class fails with any of its tests", () => {
  const all = [node("C", null, "passed", type), node("a", "C", "failed", adds), node("d", "C", "failed", drops)];
  const again = [node("C", null, "passed", type), node("a", "C", "passed", adds)];
  const first = lastResults({ 2: again, 1: all });
  assert.equal(first.get(locationKey(adds)), "passed");
  assert.equal(first.get(locationKey(drops)), "failed");
  assert.equal(first.get(locationKey(type)), "failed");
  const fixed = lastResults({ 1: all, 2: again, 3: [node("d", "C", "passed", drops)] });
  assert.equal(fixed.get(locationKey(type)), "passed");
});

test("tests with parameters share a place, and what did not finish has no result", () => {
  const cases = [node("C", null, "passed", type), node("a1", "C", "passed", adds), node("a2", "C", "failed", adds)];
  assert.equal(lastResults({ 1: cases }).get(locationKey(adds)), "failed");
  const open = [node("C", null, "running", type), node("a", "C", "running", adds), node("d", "C", "skipped", drops)];
  assert.equal(lastResults({ 1: open }).size, 0);
});

test("runs of an earlier session count until a test runs again", () => {
  const past = [[node("C", null, "passed", type), node("a", "C", "passed", adds)], [node("a", "C", "failed", adds)]];
  assert.equal(lastResults({}, past).get(locationKey(adds)), "failed");
  const now = { 1: [node("C", null, "passed", type), node("a", "C", "passed", adds)] };
  assert.equal(lastResults(now, past).get(locationKey(adds)), "passed");
});
