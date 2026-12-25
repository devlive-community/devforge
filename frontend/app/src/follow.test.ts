import assert from "node:assert/strict";
import { test } from "node:test";

import { followOn } from "./follow.ts";

function client() {
  const listeners = new Set<(params: unknown) => void>();
  return {
    listeners,
    subscribe(_topic: string, listener: (params: unknown) => void) {
      listeners.add(listener);
      return () => void listeners.delete(listener);
    },
  };
}

test("what is followed is heard until it is stopped", async () => {
  const core = client();
  const heard: unknown[] = [];
  const stop = followOn(Promise.resolve(core), "a/changed", (params) => heard.push(params));
  await Promise.resolve();
  for (const listener of core.listeners) listener(1);
  assert.deepEqual(heard, [1]);
  stop();
  assert.equal(core.listeners.size, 0);
});

test("stopping before the client is there leaves nobody listening", async () => {
  const core = client();
  followOn(Promise.resolve(core), "a/changed", () => {})();
  await new Promise((resolve) => setTimeout(resolve));
  assert.equal(core.listeners.size, 0);
});
