import assert from "node:assert/strict";
import { test } from "node:test";

import { BLOCK_PIECES, EMPTY_OUTPUT, OUTPUT_LIMIT, append, upsert, type Execution } from "./model.ts";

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

const colored = "[\x1b[1;34mINFO\x1b[m] Downloaded from \x1b[36mcentral\x1b[m: https://repo.example/x.jar\n";

test("a long run of one stream stays within the limit", () => {
  let output = EMPTY_OUTPUT;
  for (let i = 0; i < 3000; i++) output = append(output, "stdout", colored.repeat(10));
  assert.equal(output.trimmed, true);
  assert.ok(output.size <= OUTPUT_LIMIT, `${output.size}`);
  const held = output.blocks.reduce((sum, b) => sum + b.pieces.reduce((n, p) => n + p.text.length, 0), 0);
  assert.equal(output.size, held, "the size counts the text shown, not the escapes");
  assert.ok(output.blocks.every((b) => b.pieces.length <= BLOCK_PIECES));
});

test("new output changes only the last blocks, which keep their ids", () => {
  let output = EMPTY_OUTPUT;
  for (let i = 0; i < 50; i++) output = append(output, "stdout", colored.repeat(10));
  const before = output.blocks;
  const after = append(output, "stdout", colored).blocks;
  assert.ok(before.length > 2);
  assert.deepEqual(after.slice(0, -1).map((b) => b.id), before.slice(0, -1).map((b) => b.id));
  before.slice(0, -1).forEach((block, at) => assert.equal(after[at], block, "an older block is the same object"));
  assert.equal(new Set(after.map((b) => b.id)).size, after.length, "ids are unique");
});

test("one huge line is cut from its start", () => {
  const output = append(EMPTY_OUTPUT, "stdout", "a".repeat(OUTPUT_LIMIT) + "tail");
  assert.equal(output.size, OUTPUT_LIMIT);
  assert.equal(output.trimmed, true);
  const text = output.blocks.flatMap((b) => b.pieces.map((p) => p.text)).join("");
  assert.equal(text.length, OUTPUT_LIMIT);
  assert.ok(text.endsWith("tail"));
});
