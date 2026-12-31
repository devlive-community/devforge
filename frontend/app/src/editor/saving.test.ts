import assert from "node:assert/strict";
import { test } from "node:test";

import { actAfter, runAction, saved, whileSaving } from "./saving.ts";

const later = (ms: number, then: () => void) => new Promise<void>((done) => setTimeout(() => { then(); done(); }, ms));

test("waits for all that is being saved, also what begins meanwhile", async () => {
  const ended: string[] = [];
  void whileSaving(later(10, () => {
    ended.push("first");
    void whileSaving(later(10, () => ended.push("second")));
  }));
  await saved();
  assert.deepEqual(ended, ["first", "second"]);
});

test("saving that fails does not keep a tab open", async () => {
  await assert.rejects(whileSaving(Promise.reject(new Error("full"))));
  await saved();
});

test("only actions that save are waited for", async () => {
  let ended = false;
  const other = runAction("platform.run", () => later(20, () => { ended = true; }));
  await saved();
  assert.equal(ended, false);
  await other;
  void runAction("platform.saveAll", () => later(5, () => { ended = false; }));
  await saved();
  assert.equal(ended, false);
});

test("an action waits until what was typed has reached the core", async () => {
  const order: string[] = [];
  actAfter(() => later(10, () => order.push("typing")));
  await runAction("platform.saveAll", () => later(0, () => order.push("save")));
  actAfter(() => Promise.resolve());
  assert.deepEqual(order, ["typing", "save"]);
});
