import assert from "node:assert/strict";
import { test } from "node:test";

import type { DocumentInfo } from "@devforge/editor";

import {
  activate,
  activeTab,
  close,
  fromSaved,
  initial,
  isSaved,
  moveTab,
  moveToSide,
  open,
  pinDocument,
  relocateDocument,
  setRatio,
  sideAt,
  split,
  tabsToClose,
  toSaved,
  type EditorLayout,
  type Tab,
} from "./layout.ts";

let counter = 0;
function tab(path: string, preview = false, id = path.length): Tab {
  counter += 1;
  const document: DocumentInfo = {
    id,
    path,
    name: path,
    version: 0,
    text: "",
    dirty: false,
    lossy: false,
    readonly: false,
    views: [],
  };
  return { key: `t${counter}`, document, preview };
}

const names = (layout: EditorLayout, group = layout.activeGroup) =>
  layout.groups[group]?.tabs
    .map((t) => `${t.document.path}${t.preview ? "*" : ""}`)
    .join(" ");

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
  layout = split(
    layout,
    "g2",
    "column",
    { group: "g3", split: "s2" },
    tab("b"),
  );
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
  assert.equal(
    layout.root.kind === "split" &&
      layout.root.second.kind === "split" &&
      layout.root.second.ratio,
    0.9,
  );
});

test("a layout is kept by file path and comes back with the tabs that still open", () => {
  let layout = initial("g1");
  layout = open(layout, tab("/a")).layout;
  layout = open(layout, tab("/b", true)).layout;
  layout = split(layout, "g1", "row", { group: "g2", split: "s1" }, tab("/c"));
  layout = setRatio(layout, "s1", 0.3);
  const saved = toSaved(layout);
  assert.deepEqual(saved, {
    version: 1,
    groups: [
      {
        tabs: [
          { path: "/a", preview: false },
          { path: "/b", preview: true },
        ],
        active: 1,
      },
      { tabs: [{ path: "/c", preview: false }], active: 0 },
    ],
    root: {
      kind: "split",
      direction: "row",
      ratio: 0.3,
      first: { kind: "group", group: 0 },
      second: { kind: "group", group: 1 },
    },
    activeGroup: 1,
  });
  assert.ok(isSaved(JSON.parse(JSON.stringify(saved))));
  assert.ok(!isSaved(null) && !isSaved({ version: 2 }));

  let n = 0;
  const ids = () => `n${++n}`;
  const restored = fromSaved(
    saved,
    [[tab("/a"), tab("/b", true)], [tab("/c")]],
    ids,
  );
  assert.equal(toSaved(restored).root.kind, "split");
  assert.deepEqual(toSaved(restored), saved);

  // /c is gone: its group goes and the other takes the whole area.
  const without = fromSaved(saved, [[tab("/a")], []], ids);
  assert.equal(without.root.kind, "group");
  assert.equal(names(without), "/a");
  assert.equal(
    activeTab(without)?.document.path,
    "/a",
    "the saved active tab is gone; the first is shown",
  );

  // Nothing opens: an empty area.
  const empty = fromSaved(saved, [[], []], ids);
  assert.equal(Object.values(empty.groups)[0]?.tabs.length, 0);
});

test("tabs follow a document whose file moved", () => {
  let layout = open(initial("g"), tab("/p/A.java", false, 7)).layout;
  layout = open(layout, tab("/p/B.java", false, 8)).layout;
  const moved = relocateDocument(layout, 7, "/q/A.java", "A.java");
  assert.deepEqual(
    moved.groups.g?.tabs.map((t) => t.document.path),
    ["/q/A.java", "/p/B.java"],
  );
  assert.equal(relocateDocument(layout, 99, "/x", "x"), layout);
});

test("closing others, those to the right or all names the right tabs", () => {
  const group = {
    id: "g",
    active: "b",
    tabs: ["a", "b", "c"].map((key) => ({ key }) as unknown as Tab),
  };
  assert.deepEqual(tabsToClose(group, "b", "others"), ["a", "c"]);
  assert.deepEqual(tabsToClose(group, "b", "right"), ["c"]);
  assert.deepEqual(tabsToClose(group, "b", "all"), ["a", "b", "c"]);
  assert.deepEqual(tabsToClose(group, "x", "others"), []);
});

test("a tab is moved within its group, to another, and into a new one", () => {
  let layout = initial("g1");
  for (const path of ["a", "b", "c"]) layout = open(layout, tab(path)).layout;
  const key = (group: string, path: string) => layout.groups[group]!.tabs.find((t) => t.document.path === path)!.key;
  layout = moveTab(layout, "g1", key("g1", "a"), "g1", 2).layout;
  assert.equal(names(layout), "b a c");
  assert.equal(activeTab(layout)?.document.path, "a");
  layout = moveTab(layout, "g1", key("g1", "c"), "g1", 0).layout;
  assert.equal(names(layout), "c b a");
  // Dropped where it is, it stays.
  assert.equal(names(moveTab(layout, "g1", key("g1", "b"), "g1", 2).layout), "c b a");

  layout = moveToSide(layout, "g1", key("g1", "b"), "g1", "left", { group: "g2", split: "s1" });
  assert.equal(names(layout, "g1"), "c a");
  assert.equal(names(layout, "g2"), "b");
  assert.equal(layout.activeGroup, "g2");
  assert.deepEqual(layout.root, {
    kind: "split",
    id: "s1",
    direction: "row",
    ratio: 0.5,
    first: { kind: "group", id: "g2" },
    second: { kind: "group", id: "g1" },
  });
  // The only tab of a group beside itself: nothing to do.
  assert.equal(moveToSide(layout, "g2", key("g2", "b"), "g2", "right", { group: "g3", split: "s2" }), layout);

  // The last tab takes its group with it.
  const moved = moveTab(layout, "g2", key("g2", "b"), "g1", 1);
  assert.equal(names(moved.layout, "g1"), "c b a");
  assert.deepEqual(moved.layout.root, { kind: "group", id: "g1" });
  assert.deepEqual(moved.closed, []);

  // A group showing the file already keeps its own tab.
  layout = split(moved.layout, "g1", "column", { group: "g4", split: "s4" }, tab("c"));
  const twice = moveTab(layout, "g4", key("g4", "c"), "g1", 3);
  assert.equal(names(twice.layout, "g1"), "c b a");
  assert.equal(activeTab(twice.layout)?.document.path, "c");
  assert.equal(twice.closed.length, 1);
});

test("a point is near a side or in the middle", () => {
  assert.equal(sideAt(0.1, 0.5), "left");
  assert.equal(sideAt(0.9, 0.2), "right");
  assert.equal(sideAt(0.5, 0.05), "top");
  assert.equal(sideAt(0.5, 0.9), "bottom");
  assert.equal(sideAt(0.4, 0.6), null);
});
