import assert from "node:assert/strict";
import { test } from "node:test";

import { buildIndex, decorationClass, decorationOf, type DecorationEntry } from "./decorationIndex.ts";

const git: DecorationEntry[] = [
  { path: "/w/src/main/A.java", kind: "modified" },
  { path: "/w/src/main/B.java", kind: "conflict" },
  { path: "/w/target", kind: "ignored", folder: true },
  { path: "/w/scratch/", kind: "untracked", folder: true },
];

test("a path takes its own mark, a folder mark above it, or contains changes", () => {
  const index = buildIndex(new Map([["git", git]]), "/w");
  assert.equal(decorationOf(index, "/w/src/main/A.java")?.kind, "modified");
  assert.equal(decorationOf(index, "/w/target/classes/A.class")?.kind, "ignored");
  assert.equal(decorationOf(index, "/w/scratch/notes.txt")?.kind, "untracked");
  // The folders above a change hold its strongest change, up to the project's own folder.
  const src = decorationOf(index, "/w/src");
  assert.equal(src?.contains, true);
  assert.equal(decorationClass(src), "text-info");
  assert.equal(decorationOf(index, "/"), null);
  assert.equal(decorationOf(index, "/w/README.md"), null);
  // Windows separators match too.
  assert.equal(decorationOf(index, "\\w\\src\\main\\A.java")?.kind, "modified");
});

test("the strongest mark wins when plugins disagree", () => {
  const index = buildIndex(
    new Map([
      ["a", [{ path: "/w/A.java", kind: "modified" } as DecorationEntry]],
      ["b", [{ path: "/w/A.java", kind: "conflict" } as DecorationEntry]],
    ]),
    "/w",
  );
  assert.equal(decorationOf(index, "/w/A.java")?.kind, "conflict");
  assert.equal(decorationClass(decorationOf(index, "/w/A.java")), "text-danger");
});
