import assert from "node:assert/strict";
import { test } from "node:test";

import type { Step } from "./agentModel.ts";
import { cachedShare, firstTokenOf, guessTokens, lastRequests, speedOf } from "./pace.ts";

const usage = (output: number) => ({ input: 100, output, cacheRead: 300, cacheWrite: 0 });

test("the speed is that between the first and the last token", () => {
  assert.equal(speedOf([{ ms: 3000, first: 1000, usage: usage(100) }]), 50);
  assert.equal(speedOf([{ ms: 3000, first: 1000, usage: usage(100) }, { ms: 1500, first: 500, usage: usage(200) }]), 100);
  // Not timed, answered at once, and failed.
  assert.equal(speedOf([{ ms: 3000, usage: usage(100) }, { ms: 1000, first: 990, usage: usage(100) }, { ms: 5000, first: 100 }]), null);
});

test("the cache's share is of all that was sent", () => {
  assert.equal(cachedShare(usage(5)), 0.75);
  assert.equal(cachedShare({ input: 0, output: 0, cacheRead: 0, cacheWrite: 0 }), null);
});

test("the requests of the last task count", () => {
  const started: Step = { kind: "started", model: "m", context: 1, compactAt: 1 };
  const request = (first: number): Step => ({ kind: "request", model: "m", ms: 2000, first });
  const last = lastRequests([started, request(9), started, request(100), request(300)]);
  assert.equal(last.length, 2);
  assert.equal(firstTokenOf(last), 200);
  assert.equal(firstTokenOf([]), null);
});

test("tokens are guessed for Latin and other writing", () => {
  assert.equal(guessTokens("abcdefgh"), 2);
  assert.equal(guessTokens("你好世界吗"), 4);
});
