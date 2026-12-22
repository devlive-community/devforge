import assert from "node:assert/strict";
import { test } from "node:test";

import { Namespaces } from "./namespaces.ts";

function source() {
  const loaded: string[] = [];
  const waiting: (() => void)[] = [];
  let shown = "en";
  return {
    loaded,
    /** Lets the loads asked for so far finish. */
    finish: () => waiting.splice(0).forEach((done) => done()),
    current: () => shown,
    load: (plugin: string, locale: string) =>
      new Promise<void>((done) => {
        loaded.push(`${plugin}:${locale}`);
        waiting.push(done);
      }),
    shown: () => shown,
    show: async (locale: string) => {
      shown = locale;
    },
  };
}

test("a plugin shown while the language changes gets the new language too", async () => {
  const from = source();
  const names = new Namespaces(from);
  const early = names.add(["a"]);
  const change = names.change("zh-CN", ["platform"]);
  const late = names.add(["b", "a"]);
  from.finish();
  await Promise.all([early, change, late]);
  assert.deepEqual(from.loaded, ["a:en", "platform:zh-CN", "a:zh-CN", "b:en", "b:zh-CN"]);
  assert.equal(from.current(), "zh-CN");
  const after = names.add(["c"]);
  from.finish();
  await after;
  assert.deepEqual(from.loaded.slice(5), ["c:zh-CN"], "once changed, only the language shown");
});

test("the last language asked for is the one shown", async () => {
  const from = source();
  const names = new Namespaces(from);
  const first = names.change("zh-CN", ["platform"]);
  const second = names.change("ja", ["platform"]);
  from.finish();
  await Promise.all([second, first]);
  assert.equal(from.current(), "ja");
});

test("a plugin whose messages are on their way is waited for", async () => {
  const from = source();
  const names = new Namespaces(from);
  const first = names.add(["a"]);
  let ready = false;
  const second = names.add(["a"]).then(() => (ready = true));
  await new Promise((done) => setTimeout(done));
  assert.equal(ready, false);
  from.finish();
  await Promise.all([first, second]);
  assert.deepEqual(from.loaded, ["a:en"]);
});
