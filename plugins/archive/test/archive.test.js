import assert from "node:assert/strict";
import { test } from "node:test";

import { matching, rowsOf, sizeOf, textOf, timeOf, treeOf } from "../ui/archive/list.js";

const ENTRIES = [
  ["META-INF/MANIFEST.MF", 30, 20, [2026, 1, 2, 3, 4], false],
  ["a.txt", 5, 5, null, false],
  ["org/demo/app/Main.class", 2048, 1000, null, false],
  ["org/demo/app/Util.class", 1024, 500, null, true],
];
const labels = (rows) => rows.map(({ label, depth }) => `${" ".repeat(depth)}${label}`);

test("folders come first, and lonely ones are one row", () => {
  const tree = treeOf(ENTRIES);
  assert.deepEqual([tree.count, tree.size, tree.packed], [4, 3107, 1525]);
  assert.deepEqual(labels(rowsOf(tree, new Set())), ["META-INF", "org/demo/app", "a.txt"]);
  assert.deepEqual(labels(rowsOf(tree, new Set(["org/demo/app"]))), ["META-INF", "org/demo/app", " Main.class", " Util.class", "a.txt"]);
});

test("files are found by the words of their path", () => {
  const tree = treeOf(ENTRIES);
  assert.deepEqual(labels(matching(tree, "DEMO util")), ["org/demo/app/Util.class"]);
  assert.deepEqual(matching(tree, "none"), []);
});

test("sizes and times are written for people", () => {
  assert.deepEqual([0, 1023, 1024, 15 * 1024, 3 * 1024 ** 3].map(sizeOf), ["0 B", "1023 B", "1.0 KB", "15 KB", "3.0 GB"]);
  assert.deepEqual([timeOf([2026, 1, 2, 3, 4]), timeOf(null)], ["2026-01-02 03:04", ""]);
});

test("the AI is told the files, and how to read one", () => {
  const text = textOf("a.jar", ENTRIES);
  assert.match(text, /4 files, 3107 bytes unpacked\. Read one of them as a\.jar!\/its\/path/);
  assert.match(text, /Util\.class\t1024\t\(password\)$/);
  const many = Array.from({ length: 2003 }, (_, i) => [`${i}`, 1, 1, null, false]);
  assert.match(textOf("a.zip", many), /\(3 more files are left out\)$/);
});
