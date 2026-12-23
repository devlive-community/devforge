// How the tests of a source last ended, for the marks beside its lines: the kept executions
// put together, the latest word on each test standing. Pure, so it can be tested without a page.

import { rows, type TestNode, type TestStatus } from "./tests.ts";

export type TestResult = "passed" | "failed";

/** A runner's description of where a test is, as one text: the order of its keys says nothing. */
export function locationKey(location: unknown): string {
  return JSON.stringify(location, (_key, value: unknown) =>
    value !== null && typeof value === "object" && !Array.isArray(value)
      ? Object.fromEntries(Object.entries(value).sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0)))
      : value,
  );
}

/**
 * How what is at each location (by its [`locationKey`]) last ended. What holds tests, such as a
 * class or a test with parameters, failed when any of them did, in whichever run that was. What
 * is still running, was skipped or never finished has no result. `past` holds the tests of runs
 * before those in `tests`, the latest last.
 */
export function lastResults(tests: Record<number, TestNode[]>, past: readonly TestNode[][] = []): Map<string, TestResult> {
  const latest = new Map<string, TestNode>();
  for (const nodes of past) for (const node of nodes) latest.set(node.id, node);
  const ids = Object.keys(tests)
    .map(Number)
    .sort((a, b) => a - b);
  for (const id of ids) for (const node of tests[id] ?? []) latest.set(node.id, node);
  const ended = new Map<string, TestStatus[]>();
  for (const { node, status } of rows([...latest.values()], new Set())) {
    if (node.location === null || node.location === undefined) continue;
    const key = locationKey(node.location);
    ended.set(key, [...(ended.get(key) ?? []), status]);
  }
  const results = new Map<string, TestResult>();
  for (const [key, statuses] of ended) {
    if (statuses.includes("failed")) results.set(key, "failed");
    else if (statuses.includes("passed") && !statuses.includes("running") && !statuses.includes("aborted")) results.set(key, "passed");
  }
  return results;
}
