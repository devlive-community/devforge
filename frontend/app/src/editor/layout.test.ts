import assert from "node:assert/strict";
import { test } from "node:test";

import type { DocumentInfo } from "@devforge/editor";

import {
  activate,
  activeTab,
  close,
  initial,
  open,
  pinDocument,
  setRatio,
  split,
  type EditorLayout,
  type Tab,
} from "./layout.ts";

let counter = 0;
function tab(path: string, preview = false, id = path.length): Tab {
  counter += 1;
  const document: DocumentInfo = { id, path, name: path, version: 0, text: "", dirty: false, lossy: false };
  return { key: `t${counter}`, document, preview };
}

const names = (layout: EditorLayout, group = layout.activeGroup) =>
  layout.groups[group]?.tabs.map((t) => `${t.document.path}${t.preview ? "*" : ""}`).join(" ");

test("opens tabs after the active one and reuses a tab showing the same file", () => {
  let layout = initial("g1");
  layout = open(layout, tab("a")).layout;
  layout = open(layout, tab("b")).layout;
  layout = activate(layout, "g1", layout.groups.g1!.tabs[0]!.key);
  layout = open(layout, tab("c")).layout;
  assert.equal(names(layout), "a c b");
  const again = open(layout, tab("b"));
  assert.equal(names(again.layout), "a c b");
  assert.equal(activeTab(again.layout)?.document.path, "b");
  assert.equal(again.closed.length, 1, "the new open of b is given back");
});

test("a preview tab is replaced by the next preview and kept once opened for good or edited", () => {
  let layout = initial("g1");
  layout = open(layout, tab("a")).layout;
  layout = open(layout, tab("b", true)).layout;
  const replaced = open(layout, tab("c", true, 7));
  layout = replaced.layout;
  assert.equal(names(layout), "a c*");
  assert.equal(replaced.closed[0]?.document.path, "b");
  // Opening the same file for good keeps the preview tab.
  layout = open(layout, tab("c")).layout;
  assert.equal(names(layout), "a c");
  layout = open(layout, tab("d", true, 9)).layout;
  assert.equal(names(layout), "a c d*");
  layout = pinDocument(layout, 9);
  assert.equal(names(layout), "a c d");
});

test("closing activates a neighbour and removes an emptied split group", () => {
  let layout = initial("g1");
  layout = open(layout, tab("a")).layout;
  layout = open(layout, tab("b")).layout;
  layout = split(layout, "g1", "row", { group: "g2", split: "s1" }, tab("b"));
  assert.equal(layout.activeGroup, "g2");
  assert.equal(layout.root.kind, "split");

  const b = layout.groups.g1!.tabs[1]!;
  layout = close(layout, "g1", b.key).layout;
  assert.equal(activeTab(layout, "g1")?.document.path, "a");

  const only = layout.groups.g2!.tabs[0]!;
  const outcome = close(layout, "g2", only.key);
  layout = outcome.layout;
  assert.deepEqual(layout.root, { kind: "group", id: "g1" });
  assert.equal(layout.activeGroup, "g1");
  assert.equal(layout.groups.g2, undefined);
  assert.equal(outcome.closed[0]?.key, only.key);

  // The last group stays, empty.
  const last = layout.groups.g1!.tabs[0]!;
  layout = close(layout, "g1", last.key).layout;
  assert.equal(layout.groups.g1?.tabs.length, 0);
  assert.equal(layout.groups.g1?.active, null);
});

test("splits nest and keep their ratio in bounds", () => {
  let layout = initial("g1");
  layout = split(layout, "g1", "row", { group: "g2", split: "s1" }, tab("a"));
  layout = split(layout, "g2", "column", { group: "g3", split: "s2" }, tab("b"));
  assert.deepEqual(layout.root, {
    kind: "split",
    id: "s1",
    direction: "row",
    ratio: 0.5,
    first: { kind: "group", id: "g1" },
    second: {
      kind: "split",
      id: "s2",
      direction: "column",
      ratio: 0.5,
      first: { kind: "group", id: "g2" },
      second: { kind: "group", id: "g3" },
    },
  });
  layout = setRatio(layout, "s2", 0.99);
  assert.equal(layout.root.kind === "split" && layout.root.second.kind === "split" && layout.root.second.ratio, 0.9);
});
