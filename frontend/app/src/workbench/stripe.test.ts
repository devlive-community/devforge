import assert from "node:assert/strict";
import { test } from "node:test";

import { choicesOf, fitted, scrolled } from "./stripe.ts";
import type { ToolWindow } from "./types.ts";

const window = (id: string, button = true): ToolWindow => ({
  id, plugin: "p", title: id, icon: null, anchor: "left", hasView: false, module: null, webview: null, version: "1", button,
});
const ids = (windows: ToolWindow[]) => windows.map((w) => w.id).join("");
const some = (names: string) => [...names].map((id) => window(id));
const none = () => false;

test("all buttons are shown where there is room", () => {
  const { top, bottom, rest } = fitted(some("ab"), some("xyz"), {}, none, 5);
  assert.deepEqual([ids(top), ids(bottom), ids(rest)], ["ab", "xyz", ""]);
});

test("those that do not fit are left to the rest", () => {
  const { top, bottom, rest } = fitted(some("ab"), some("uvwxyz"), {}, none, 6);
  assert.deepEqual([ids(top), ids(bottom), ids(rest)], ["ab", "uvw", "xyz"]);
});

test("the user's choice goes before the plugin's", () => {
  const windows = [window("a"), window("b", false), window("c", false)];
  const { top, rest } = fitted(windows, [], choicesOf({ a: false, b: true, c: "yes" }), none, 9);
  assert.deepEqual([ids(top), ids(rest)], ["b", "ac"]);
});

test("an open window keeps its button", () => {
  const hidden = fitted([window("a"), window("b", false)], [], {}, (w) => w.id === "b", 9);
  assert.equal(ids(hidden.top), "ab");
  const crowded = fitted([], some("uvwxyz"), {}, (w) => w.id === "z", 4);
  assert.deepEqual([ids(crowded.bottom), ids(crowded.rest)], ["uvz", "wxy"]);
});

test("the buttons that scroll are all there, as the user chose", () => {
  const windows = [...some("uvwxyz"), window("h", false), window("o", false)];
  assert.equal(ids(scrolled(windows, { v: false }, (w) => w.id === "o")), "uwxyzo");
});
