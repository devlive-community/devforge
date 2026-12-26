import assert from "node:assert/strict";
import { test } from "node:test";

import { editorFor, type FileEditorInfo } from "./fileEditorFor.ts";

const editor = (id: string, ...extensions: string[]): FileEditorInfo => ({ plugin: "p", version: "1", id, title: "t", extensions, module: "m" });

test("a file is shown by the first editor that takes its name", () => {
  const editors = [editor("a", ".one", ".two"), editor("b", ".two", ".three")];
  assert.equal(editorFor(editors, "/work/x.two")?.id, "a");
  assert.equal(editorFor(editors, "C:\\work\\X.THREE")?.id, "b");
  assert.equal(editorFor(editors, "/work/one"), null);
});
