import assert from "node:assert/strict";
import { test } from "node:test";

import { GROUP_TYPE, moved, startedBy } from "./group.ts";

const group = (name: string, ...configurations: string[]) => ({ name, type: GROUP_TYPE, options: { configurations } });
const one = (name: string) => ({ name, type: "x", options: {} });

test("a group stands for what it starts, groups in it opened", () => {
  const all = [one("api"), one("web"), group("both", "api", "web"), group("all", "both", "api", "all")];
  assert.deepEqual(startedBy("api", all), ["api"]);
  assert.deepEqual(startedBy("all", all), ["api", "web"]);
});

test("an entry moves up and down", () => {
  assert.deepEqual(moved(["a", "b", "c"], 2, -1), ["a", "c", "b"]);
  assert.deepEqual(moved(["a", "b", "c"], 0, 1), ["b", "a", "c"]);
});
