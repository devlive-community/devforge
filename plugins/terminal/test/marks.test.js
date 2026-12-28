import assert from "node:assert/strict";
import { test } from "node:test";

import { folderOf, followShell, jumpFrom } from "../ui/marks.js";

test("the folder a shell says it is in", () => {
  assert.equal(folderOf("file:///w/my app/100%25"), "/w/my app/100%");
  assert.equal(folderOf("file://localhost/w/%E4%BD%A0"), "/w/你");
  assert.equal(folderOf("file:///w/50%"), "/w/50%");
  assert.equal(folderOf("file://server.example.com/home/me"), null);
  assert.equal(folderOf("nonsense"), null);
});

test("commands before and after what is shown", () => {
  const lines = [0, 5, 20];
  assert.equal(jumpFrom(lines, 20, -1), 5);
  assert.equal(jumpFrom(lines, 0, -1), null);
  assert.equal(jumpFrom(lines, 5, 1), 20);
  assert.equal(jumpFrom(lines, 20, 1), null);
});

test("a command is marked once, also when the shell says everything twice", () => {
  /** @type {Map<number, (data: string) => boolean>} */
  const handlers = new Map();
  /** @type {number[]} */
  const marked = [];
  let row = 0;
  const terminal = {
    parser: { registerOscHandler: (/** @type {number} */ code, /** @type {(data: string) => boolean} */ handler) => handlers.set(code, handler) },
    registerMarker: () => ({ line: row, isDisposed: false, dispose() { this.isDisposed = true; } }),
    registerDecoration: (/** @type {{ marker: { line: number } }} */ { marker }) => void marked.push(marker.line),
  };
  const shell = followShell(/** @type {any} */ (terminal), { title: String, onFolder() {} });
  const say = (/** @type {string[]} */ ...marks) => marks.forEach((mark) => handlers.get(133)?.(mark));
  handlers.get(7)?.("file:///w/one");
  // A new shell: nothing ran yet.
  say("A", "D;0", "A", "B", "C", "C;", "D;3");
  handlers.get(7)?.("file:///w/two");
  row = 5;
  say("A", "D;3", "A", "B");
  assert.deepEqual(marked, [0]);
  assert.equal(shell.folderAt(4), "/w/one");
  assert.equal(shell.folderAt(5), "/w/two");
});
