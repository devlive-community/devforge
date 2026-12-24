import assert from "node:assert/strict";
import { test } from "node:test";

import { noteFiles, pattern } from "./notes.ts";

test("words are found whole, whatever they are made of", () => {
  assert.equal(pattern(["TODO", " FIXME ", ""]), "\\bTODO\\b|\\bFIXME\\b");
  assert.equal(pattern(["@todo", "待办", "a.b"]), "@todo\\b|待办|\\ba\\.b\\b");
  assert.equal(pattern([]), null);
  assert.equal(pattern(undefined), null);
});

const line = (number: number, preview: string, from: number, to: number, previewStart = 0) => ({ line: number, preview, previewStart, ranges: [[from, to]] as [number, number][] });

test("notes are listed by file without the marks of their comment", () => {
  const files = [
    { path: "/p/b.ts", relative: "b.ts", lines: [line(3, "  // TODO: tidy up", 5, 9)] },
    { path: "/p/a.html", relative: "a.html", lines: [line(0, "<!-- FIXME later -->", 5, 10), line(9, "/* TODO */", 13, 17, 10)] },
  ];
  assert.deepEqual(
    noteFiles(files, "").map((f) => [f.relative, f.notes.map((n) => [n.word, n.text])]),
    [
      ["a.html", [["FIXME", "later"], ["TODO", ""]]],
      ["b.ts", [["TODO", "tidy up"]]],
    ],
  );
  assert.deepEqual(noteFiles(files, "TIDY").map((f) => f.relative), ["b.ts"]);
  assert.equal(noteFiles(files, "a.html")[0]?.notes.length, 2);
  assert.deepEqual(noteFiles(files, "nothing"), []);
});
