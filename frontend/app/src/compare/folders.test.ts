import assert from "node:assert/strict";
import { test } from "node:test";

import { copyOf, fileIn, kindOf, shownEntries } from "./folders.ts";

const entries = [{ path: "src/Main.java", left: 3, right: 4 }, { path: "src/old.txt", left: 0 }, { path: "docs/new.md", right: 9 }];

test("entries are told apart and filtered", () => {
  assert.deepEqual(entries.map(kindOf), ["changed", "left", "right"]);
  const paths = (kind: Parameters<typeof shownEntries>[1], query: string) => shownEntries(entries, kind, query).map((entry) => entry.path);
  assert.deepEqual(paths("any", "SRC main"), ["src/Main.java"]);
  assert.deepEqual(paths("left", ""), ["src/old.txt"]);
  assert.deepEqual(paths("right", "src"), []);
});

test("only what the other side has is copied, and what is replaced is counted", () => {
  assert.deepEqual(copyOf(entries, "right"), { paths: ["src/Main.java", "src/old.txt"], replaced: 1 });
  assert.deepEqual(copyOf(entries, "left"), { paths: ["src/Main.java", "docs/new.md"], replaced: 1 });
});

test("a path is written the way its folder is", () => {
  assert.equal(fileIn("/a/b/", "c/d.txt"), "/a/b/c/d.txt");
  assert.equal(fileIn("C:\\a", "c/d.txt"), "C:\\a\\c\\d.txt");
});
