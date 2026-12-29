import assert from "node:assert/strict";
import { test } from "node:test";

import { remember, takeLast, type ClosedFile } from "./closed.ts";

test("the file closed last comes back first, and each only once", () => {
  let closed: ClosedFile[] = [];
  for (const file of [{ path: "a", line: 3 }, { path: "b" }, { path: "a", line: 7 }]) closed = remember(closed, file);
  const first = takeLast(closed, new Set());
  assert.deepEqual(first.file, { path: "a", line: 7 });
  const second = takeLast(first.rest, new Set());
  assert.deepEqual(second.file, { path: "b" });
  assert.equal(takeLast(second.rest, new Set()).file, undefined);
});

test("a file that is open again is passed over", () => {
  const closed = [{ path: "a" }, { path: "b" }];
  assert.deepEqual(takeLast(closed, new Set(["b"])), { file: { path: "a" }, rest: [] });
});

test("only so many are remembered", () => {
  let closed: ClosedFile[] = [];
  for (let i = 0; i < 80; i++) closed = remember(closed, { path: `${i}` });
  assert.equal(closed.length, 50);
  assert.equal(closed[0]?.path, "30");
});
