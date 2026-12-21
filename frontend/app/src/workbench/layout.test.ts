import assert from "node:assert/strict";
import { test } from "node:test";

import { DEFAULT_LAYOUT, MAX_PANEL, MIN_PANEL, adopt, close, keptLayout, onAnchor, resize, sameLayout, toggle } from "./layout.ts";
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

test("a kept layout is read leniently and comes back as its windows arrive", () => {
  assert.equal(keptLayout(null), null);
  assert.equal(keptLayout({ left: { open: null, size: 200 } }), null);
  const kept = keptLayout({
    left: { open: "p.structure", size: 99999 },
    right: { open: 3, size: 300 },
    bottom: { open: "p.terminal", size: 240 },
  });
  assert.deepEqual(kept, {
    left: { open: "p.structure", size: MAX_PANEL },
    right: { open: null, size: 300 },
    bottom: { open: "p.terminal", size: 240 },
  });
  if (!kept) return;
  // The terminal's plugin is not up yet: the left panel comes back, the bottom one waits.
  const first = adopt(kept, DEFAULT_LAYOUT, [project, structure]);
  assert.equal(first.done, false);
  assert.equal(first.layout.left.open, "p.structure");
  assert.equal(first.layout.bottom.open, DEFAULT_LAYOUT.bottom.open);
  assert.equal(first.layout.bottom.size, 240);
  const next = adopt(kept, first.layout, [project, structure, terminal]);
  assert.equal(next.done, true);
  assert.equal(next.layout.bottom.open, "p.terminal");
  assert.ok(sameLayout(next.layout, adopt(kept, next.layout, [project, structure, terminal]).layout));
  assert.ok(!sameLayout(first.layout, next.layout));
});
