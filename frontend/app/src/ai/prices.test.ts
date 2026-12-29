import assert from "node:assert/strict";
import { test } from "node:test";

import type { Step } from "./agentModel.ts";
import { coinText, amountOf, moneyText, pricesOf, spentOn, usageOf } from "./prices.ts";

const tokens = (input: number, output: number, cacheRead = 0) => ({ input, output, cacheRead, cacheWrite: 0 });
const request = (provider: string | undefined, model: string, usage: ReturnType<typeof tokens>): Step => ({ kind: "request", model, ms: 1, usage, ...(provider ? { provider } : {}) });

test("a session costs what each model in it does", () => {
  const prices = pricesOf({ "a m": { input: 2, cached: 0.5, output: 8, currency: "¥" }, "b n": { input: 1, output: 1, currency: "$" }, "c x": { input: 1 } });
  assert.deepEqual(Object.keys(prices), ["a m", "b n"]);
  const steps = [request("a", "m", tokens(500_000, 100_000, 1_000_000)), request(undefined, "m", tokens(500_000, 0)), request("b", "n", tokens(1_000, 0))];
  const spent = spentOn(steps, prices);
  assert.deepEqual([...(spent ?? [])], [["¥", 3.3], ["$", 0.001]]);
  assert.equal(moneyText(spent ?? new Map(), "en"), "¥3.30 + $0.001");
  assert.equal(spentOn([...steps, request("c", "x", tokens(1, 1))], prices), null, "one without a price");
  assert.equal(spentOn([], prices), null);
});

test("amounts are typed with a point or a comma", () => {
  assert.deepEqual(["2.5", "2,5", " .4 ", "", "x", "-1", "1.2.3"].map(amountOf), [2.5, 2.5, 0.4, undefined, null, null, null]);
});

test("the tokens of the last task are told from all", () => {
  const started: Step = { kind: "started", model: "m", context: 1, compactAt: 1 };
  const used = usageOf([started, request("a", "m", tokens(5, 1)), started, request("a", "m", tokens(7, 2, 3))]);
  assert.deepEqual(used, { last: tokens(7, 2, 3), total: tokens(12, 3, 3) });
});

test("money is written by the code of its currency", () => {
  assert.equal(coinText(0.25, "USD", "en"), "$0.25");
  assert.equal(coinText(0.0012, "USD", "en"), "$0.0012");
  assert.equal(coinText(2, "credits", "en"), "2 credits");
});
