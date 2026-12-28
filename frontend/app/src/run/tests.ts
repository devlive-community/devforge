// The tests of an execution, as the core reports them (crates/app/devforge-desktop/src/test_events.rs),
// kept pure so they can be tested without a page.

export type TestStatus = "running" | "passed" | "failed" | "skipped" | "aborted";

export interface TestNode {
  id: string;
  parent: string | null;
  name: string;
  kind: "suite" | "test";
  status: TestStatus;
  millis: number | null;
  message: string | null;
  trace: string | null;
  expected: string | null;
  actual: string | null;
  /** The runner's own description of where the test is, handed back to find its source. */
  location: unknown;
}

/** Adds `node` or replaces the one with its id, keeping the order they started in. */
export function upsertNode(nodes: TestNode[], node: TestNode): TestNode[] {
  const at = nodes.findIndex((n) => n.id === node.id);
  if (at < 0) return [...nodes, node];
  const next = nodes.slice();
  next[at] = node;
  return next;
}

/** A node with its place in the tree. */
export interface Row {
  node: TestNode;
  depth: number;
  /** What it shows: its own status for a test, the worst of what it holds for a suite. */
  status: TestStatus;
  hasChildren: boolean;
}

const WORST: TestStatus[] = ["failed", "aborted", "running", "passed", "skipped"];

function worse(a: TestStatus, b: TestStatus): TestStatus {
  return WORST.indexOf(a) <= WORST.indexOf(b) ? a : b;
}

/**
 * The rows to show, depth first in the order the nodes started, without what sits under a
 * `collapsed` suite. Nodes whose parent is unknown sit at the top; a suite with a single child
 * suite and nothing else (an engine holding a class) is left out, its child taking its place.
 */
export function rows(nodes: TestNode[], collapsed: ReadonlySet<string>): Row[] {
  const ids = new Set(nodes.map((n) => n.id));
  const children = new Map<string | null, TestNode[]>();
  for (const node of nodes) {
    const parent = node.parent !== null && ids.has(node.parent) ? node.parent : null;
    children.set(parent, [...(children.get(parent) ?? []), node]);
  }
  const statuses = new Map<string, TestStatus>();
  const statusOf = (node: TestNode): TestStatus => {
    const known = statuses.get(node.id);
    if (known) return known;
    const kids = children.get(node.id) ?? [];
    let status: TestStatus = node.kind === "test" || kids.length === 0 ? node.status : "skipped";
    for (const kid of kids) status = worse(status, statusOf(kid));
    if (node.kind === "suite" && kids.length > 0 && node.status === "running") status = worse(status, "running");
    if (node.kind === "suite" && node.status === "failed") status = "failed";
    statuses.set(node.id, status);
    return status;
  };
  const out: Row[] = [];
  const visit = (parent: string | null, depth: number) => {
    for (const node of children.get(parent) ?? []) {
      const kids = children.get(node.id) ?? [];
      const only = kids.length === 1 ? kids[0] : undefined;
      if (node.kind === "suite" && only?.kind === "suite" && depth === 0) {
        visit(node.id, depth);
        continue;
      }
      out.push({ node, depth, status: statusOf(node), hasChildren: kids.length > 0 });
      if (!collapsed.has(node.id)) visit(node.id, depth + 1);
    }
  };
  visit(null, 0);
  return out;
}

/** How many tests ended each way, and how many there are. */
export function counts(nodes: TestNode[]): Record<TestStatus, number> & { total: number } {
  const result = { running: 0, passed: 0, failed: 0, skipped: 0, aborted: 0, total: 0 };
  for (const node of nodes) {
    if (node.kind !== "test") continue;
    result[node.status] += 1;
    result.total += 1;
  }
  return result;
}

/** The tests to run again: those that failed or did not finish. */
export function failedIds(nodes: TestNode[]): string[] {
  return nodes.filter((n) => n.kind === "test" && (n.status === "failed" || n.status === "aborted")).map((n) => n.id);
}

/** How a test ended once. */
export interface TestEnd {
  /** When, in milliseconds since 1970. */
  ended: number;
  passed: boolean;
  millis: number | null;
}

/** What the ends of a test come to: how many failed, and how long it usually takes. */
export function summary(ends: TestEnd[]): { total: number; failed: number; usual: number | null } {
  const times = ends.flatMap((end) => (end.passed && end.millis !== null ? [end.millis] : [])).sort((a, b) => a - b);
  return { total: ends.length, failed: ends.filter((end) => !end.passed).length, usual: times[times.length >> 1] ?? null };
}

/** How high the bar of each end is, of 1: by its time, and never too low to see or point at. */
export function heights(ends: TestEnd[]): number[] {
  const most = Math.max(1, ...ends.map((end) => end.millis ?? 0));
  return ends.map((end) => 0.3 + (0.7 * (end.millis ?? 0)) / most);
}

/** A duration for people: `850 ms`, `2.4 s`. */
export function durationText(millis: number | null): string {
  if (millis === null) return "";
  return millis < 1000 ? `${millis} ms` : `${(millis / 1000).toFixed(1)} s`;
}
