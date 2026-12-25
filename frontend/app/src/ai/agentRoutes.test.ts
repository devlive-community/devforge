import assert from "node:assert/strict";
import { test } from "node:test";

import { effortsOf, keyOf, optionsOf, routeOf, sent, type Routes } from "./agentRoutes.ts";

const routes: Routes = {
  default: { provider: "a.p", model: "big" },
  providers: [
    { id: "a.p", plugin: "a", title: "A", models: [{ id: "big", title: "Big", efforts: ["low", "high"] }] },
    { id: "b.p", plugin: "b", title: "B", models: [{ id: "my model", efforts: [] }] },
  ],
};
const say = (_plugin: string, text: string) => text;

test("models are listed with their provider, a chosen one that is gone as well", () => {
  assert.deepEqual(optionsOf(routes, null, say).map((o) => o.label), ["Big · A", "my model · B"]);
  const gone = { provider: "c.p", model: "old" };
  assert.deepEqual(optionsOf(routes, gone, say)[0], { value: "c.p old", label: "old" });
  assert.deepEqual(optionsOf(null, null, say), []);
});

test("an option leads back to its model", () => {
  const mine = { provider: "b.p", model: "my model" };
  assert.deepEqual(routeOf(keyOf(mine)), mine);
  assert.equal(routeOf(keyOf(null)), null);
});

test("efforts are those of the model in use", () => {
  assert.deepEqual(effortsOf(routes, null), ["low", "high"]);
  assert.deepEqual(effortsOf(routes, { provider: "b.p", model: "my model" }), []);
  assert.equal(sent({ input: 1, output: 9, cacheRead: 2, cacheWrite: 3 }), 6);
});
