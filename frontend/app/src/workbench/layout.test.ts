import assert from "node:assert/strict";
import { test } from "node:test";

import { DEFAULT_LAYOUT, MAX_PANEL, MIN_PANEL, close, onAnchor, resize, toggle } from "./layout.ts";
import type { ToolWindow } from "./types.ts";

const project: ToolWindow = { id: "p.project", plugin: "p", title: "t", icon: null, anchor: "left", hasView: false, module: null, webview: null, version: "1" };
const structure: ToolWindow = { id: "p.structure", plugin: "p", title: "t", icon: null, anchor: "left", hasView: false, module: null, webview: null, version: "1" };
const terminal: ToolWindow = { id: "p.terminal", plugin: "p", title: "t", icon: null, anchor: "bottom", hasView: false, module: null, webview: null, version: "1" };

test("toggling opens a window, switches within an anchor and closes it again", () => {
  let layout = toggle(DEFAULT_LAYOUT, project);
  assert.equal(layout.left.open, "p.project");
  layout = toggle(layout, terminal);
  assert.equal(layout.bottom.open, "p.terminal");
  layout = toggle(layout, structure);
  assert.equal(layout.left.open, "p.structure");
  layout = toggle(layout, structure);
  assert.equal(layout.left.open, null);
  assert.equal(close(layout, "bottom").bottom.open, null);
  assert.equal(DEFAULT_LAYOUT.left.open, null, "the input is never changed");
});

test("resizing stays within bounds and leaves room for the editor", () => {
  assert.equal(resize(DEFAULT_LAYOUT, "left", 10).left.size, MIN_PANEL);
  assert.equal(resize(DEFAULT_LAYOUT, "left", 1e9).left.size, MAX_PANEL);
  assert.equal(resize(DEFAULT_LAYOUT, "left", 500, 400).left.size, 400);
  assert.equal(resize(DEFAULT_LAYOUT, "left", 500, 50).left.size, MIN_PANEL);
  assert.equal(resize(DEFAULT_LAYOUT, "right", 333.6).right.size, 334);
});

test("lists the windows of one anchor", () => {
  assert.deepEqual(onAnchor([project, terminal, structure], "left"), [project, structure]);
});
