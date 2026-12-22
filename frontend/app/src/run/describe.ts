// What ran last, as text for the AI (`@run`): how it ended, the tests that failed and the end
// of its output. Kept pure so it can be tested without a page.

import type { Execution, Output } from "./model.ts";
import { counts, type TestNode } from "./tests.ts";

/** Characters of output, and of each failed test's trace, told at most. */
const OUTPUT_CHARS = 12_000;
const TRACE_CHARS = 2_000;
/** Failed tests told at most. */
const FAILED_TESTS = 20;

function ending(execution: Execution): string {
  if (execution.stopped) return "stopped by the user";
  switch (execution.state) {
    case "starting":
    case "running":
      return "still running";
    case "failed":
      return `could not be started (${execution.error?.code ?? "unknown"})`;
    case "exited":
      return execution.signal !== null ? `ended by signal ${execution.signal}` : `exit code ${execution.exitCode ?? "unknown"}`;
  }
}

function failure(test: TestNode): string {
  const parts = [`FAILED ${test.name}${test.message ? `: ${test.message}` : ""}`];
  if (test.expected !== null || test.actual !== null) parts.push(`expected: ${test.expected ?? ""}\nactual: ${test.actual ?? ""}`);
  if (test.trace) parts.push(test.trace.slice(0, TRACE_CHARS));
  return parts.join("\n");
}

export function describeRun(execution: Execution, output: Output | undefined, tests: TestNode[] | undefined): string {
  const parts = [`${execution.build ? `${execution.build} project` : execution.name}: ${ending(execution)}`];
  if (tests && tests.length > 0) {
    const { total, passed, failed, skipped } = counts(tests);
    parts.push(`Tests: ${total}, passed ${passed}, failed ${failed}, skipped ${skipped}`);
    const failures = tests.filter((test) => test.status === "failed" && (test.kind === "test" || test.message));
    parts.push(...failures.slice(0, FAILED_TESTS).map(failure));
    if (failures.length > FAILED_TESTS) parts.push(`(${failures.length - FAILED_TESTS} more failed)`);
  }
  const text = (output?.blocks ?? []).map((block) => block.pieces.map((piece) => piece.text).join("")).join("");
  if (text.trim()) {
    const cut = text.length > OUTPUT_CHARS;
    parts.push(`Output${cut ? " (its end)" : ""}:\n${cut ? text.slice(-OUTPUT_CHARS) : text}`);
  }
  return parts.join("\n\n");
}
