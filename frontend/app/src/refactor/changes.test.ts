import assert from "node:assert/strict";
import { test } from "node:test";

import { canApply, fileState, keptFiles, setEdit, setFile, splitPath, withEdits, type FilePreview, type Preview } from "./changes.ts";

const file: FilePreview = {
  id: "c0",
  path: "/p/Use.java",
  kind: "edit",
  edits: [
    { id: "c0e0", line: 0, category: "code", before: "", after: "", removed: [0, 0], added: [0, 0] },
    { id: "c0e1", line: 1, category: "comment", before: "", after: "", removed: [0, 0], added: [0, 0] },
  ],
  before: "",
  after: "",
};
const move: FilePreview = { id: "c1", path: "/p/Foo.java", kind: "move", to: "/p/Bar.java", edits: [], before: "x", after: "x" };

test("files are kept whole, in part or not at all", () => {
  assert.equal(fileState(file, new Set()), true);
  assert.equal(fileState(file, new Set(["c0e1"])), "mixed");
  assert.equal(fileState(file, new Set(["c0e0", "c0e1"])), false);
  assert.equal(fileState(move, new Set(["c1"])), false);

  const none = setFile(file, new Set(), false);
  assert.deepEqual([...none].sort(), ["c0", "c0e0", "c0e1"]);
  assert.deepEqual([...setFile(file, none, true)], []);
  // Keeping one edit of a file left out brings the file back with it.
  assert.deepEqual([...setEdit(file, "c0e0", none, true)].sort(), ["c0e1"]);
  assert.equal(keptFiles([file, move], new Set(["c1"])), 1);
});

test("only change sets without errors and with something kept apply", () => {
  const preview: Preview = { files: [file], conflicts: [{ severity: "warning", key: "w", params: {} }] };
  assert.equal(canApply(preview, new Set()), true);
  assert.equal(canApply(preview, new Set(["c0"])), false);
  assert.equal(canApply({ ...preview, conflicts: [{ severity: "error", key: "e", params: {} }] }, new Set()), false);
});

test("kept edits apply at byte offsets", () => {
  const text = "// é Foo\nclass Foo {}";
  const edits = [
    { id: "a", start: 6, end: 9, text: "Bar" },
    { id: "b", start: 16, end: 19, text: "Bar" },
  ];
  assert.equal(withEdits(text, edits, new Set()), "// é Bar\nclass Bar {}");
  assert.equal(withEdits(text, edits, new Set(["a"])), "// é Foo\nclass Bar {}");
  assert.deepEqual(splitPath("/p/src/A.java"), { name: "A.java", folder: "/p/src" });
});
