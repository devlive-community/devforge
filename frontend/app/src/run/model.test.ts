import assert from "node:assert/strict";
import { test } from "node:test";

import { EMPTY_OUTPUT, OUTPUT_LIMIT, append, upsert, type Execution } from "./model.ts";

test("output of one stream runs on; another starts a new block", () => {
  let output = append(EMPTY_OUTPUT, "command", "java Main\n");
  output = append(output, "stdout", "\x1b[32mok");
  output = append(output, "stdout", " still green\n");
  output = append(output, "stderr", "oops\n");
  assert.deepEqual(
    output.blocks.map((b) => [b.stream, b.pieces.map((p) => p.text).join("")]),
    [
      ["command", "java Main\n"],
      ["stdout", "ok still green\n"],
      ["stderr", "oops\n"],
    ],
  );
  assert.equal(output.blocks[1]?.pieces[1]?.style.fg, 2, "a color carries across chunks");
});

test("old output is dropped beyond the limit", () => {
  let output = append(EMPTY_OUTPUT, "stdout", "a".repeat(OUTPUT_LIMIT - 10));
  output = append(output, "stderr", "b".repeat(20));
  assert.equal(output.trimmed, true);
  assert.equal(output.blocks.length, 1);
  assert.equal(output.size, 20);
});

test("executions are replaced by id", () => {
  const run = (id: number, state: Execution["state"]): Execution => ({
    id,
    name: "App",
    type: "t",
    started: 0,
    state,
    exitCode: null,
    signal: null,
    error: null,
    stopped: false,
  });
  const list = upsert(upsert([], run(1, "starting")), run(2, "running"));
  assert.deepEqual(
    upsert(list, run(1, "exited")).map((e) => [e.id, e.state]),
    [
      [1, "exited"],
      [2, "running"],
    ],
  );
});
