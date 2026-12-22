import assert from "node:assert/strict";
import { test } from "node:test";

import { openMatches } from "./searchTree.ts";
import type { Item } from "./types.ts";

const folder = (id: string): Item => ({ id, hasChildren: true });
const file = (id: string): Item => ({ id, hasChildren: false });
const keyOf = (item: Item) => String(item.id);
const always = () => true;

const tree: Record<string, Item[]> = {
  src: [folder("src/main"), folder("src/test")],
  "src/main": [file("src/main/Greeter.java")],
  "src/test": [file("src/test/GreeterTest.java")],
  empty: [],
};
const load = async (key: string) => {
  const items = tree[key];
  if (!items) throw new Error(key);
  return items;
};

test("the folders down to the matches are opened", async () => {
  const opened = await openMatches([folder("src"), file("Greeter.md")], keyOf, load, always);
  assert.deepEqual([...opened.keys()], ["src", "src/main", "src/test"]);
  assert.deepEqual(opened.get("src/main"), tree["src/main"]);
});

test("a folder with nothing to show, or that cannot be read, stays closed", async () => {
  const opened = await openMatches([folder("empty"), folder("gone"), folder("src/main")], keyOf, load, always);
  assert.deepEqual([...opened.keys()], ["src/main"]);
});

test("only so many folders open, the nearest first", async () => {
  const opened = await openMatches([folder("src"), folder("src/main")], keyOf, load, always, 3);
  assert.deepEqual([...opened.keys()], ["src", "src/main"]);
  // The third was src/main again, below src.
  const two = await openMatches([folder("src")], keyOf, load, always, 2);
  assert.deepEqual([...two.keys()], ["src", "src/main"]);
});

test("a search given up asks for nothing more", async () => {
  const asked: string[] = [];
  let live = true;
  await openMatches(
    [folder("src")],
    keyOf,
    async (key) => {
      asked.push(key);
      live = false;
      return load(key);
    },
    () => live,
  );
  assert.deepEqual(asked, ["src"]);
});
