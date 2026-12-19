import assert from "node:assert/strict";
import { test } from "node:test";

import { expired, pollStep } from "./polling.ts";

test("a device sign-in asks again until the service says how it ended", () => {
  assert.deepEqual(pollStep("pending", 5), { wait: 5 });
  assert.deepEqual(pollStep("slowDown", 5), { wait: 10 });
  assert.deepEqual(pollStep("pending", 0), { wait: 1 });
  assert.deepEqual(pollStep("done", 5), { outcome: "done" });
  assert.deepEqual(pollStep("denied", 5), { outcome: "denied" });
});

test("a device sign-in ends when its code does", () => {
  assert.equal(expired(0, 900, 899_000), false);
  assert.equal(expired(0, 900, 900_000), true);
  assert.equal(expired(0, 0, 10_000_000), false);
});
