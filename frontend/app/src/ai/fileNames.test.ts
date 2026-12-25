import assert from "node:assert/strict";
import { test } from "node:test";

import { inserted, mentionOf, partsOf, placeIn, within } from "./fileNames.ts";

test("a text naming a file tells its name and line", () => {
  assert.deepEqual(placeIn("src/a.rs"), { name: "src/a.rs" });
  assert.deepEqual(placeIn("src/a.rs:12"), { name: "src/a.rs", line: 12 });
  assert.deepEqual(placeIn("a.rs:12-20"), { name: "a.rs", line: 12 });
  assert.deepEqual(placeIn("a.rs#L7-L9"), { name: "a.rs", line: 7 });
  for (const other of ["main", "https://a.b/c.html", "run(a.b)", "...", "a.*"]) assert.equal(placeIn(other), null, other);
});

test("files are found among words", () => {
  assert.deepEqual(partsOf("看src/a.rs:3，再说"), [{ text: "看" }, { text: "src/a.rs:3", place: { name: "src/a.rs", line: 3 } }, { text: "，再说" }]);
  assert.deepEqual(partsOf("@file:pom.xml, ok?"), [{ text: "@file:pom.xml", place: { name: "pom.xml" } }, { text: ", ok?" }]);
  assert.deepEqual(partsOf("@file:Makefile"), [{ text: "@file:Makefile", place: { name: "Makefile" } }]);
  assert.deepEqual(partsOf("and/or nothing"), [{ text: "and/or nothing" }]);
});

test("a dropped file is mentioned by its path in the project", () => {
  assert.equal(within("/w/demo", "/w/demo/src/a.rs"), "src/a.rs");
  assert.equal(within("C:\\w", "C:\\w\\a.rs"), "a.rs");
  assert.equal(within("/w/demo", "/w/demo2/a.rs"), null);
  assert.equal(mentionOf("file", "src/a.rs"), "@file:src/a.rs");
  assert.equal(mentionOf("folder", "my docs"), "@folder my docs");
  assert.deepEqual(inserted("look at", "@file:a", 7, 7), { text: "look at @file:a ", at: 16 });
  assert.deepEqual(inserted("a b", "x", 2, 2), { text: "a x b", at: 4 });
});
