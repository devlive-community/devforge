import assert from "node:assert/strict";
import { test } from "node:test";

import { defaultKeymap } from "@codemirror/commands";
import { searchKeymap } from "@codemirror/search";
import { EditorState } from "@codemirror/state";

import { commentSigns, withoutWindowKeys } from "./lines.ts";

test("the window's keys are not the editor's, which has all of them", () => {
  const all = [...searchKeymap, ...defaultKeymap];
  const left = withoutWindowKeys(all);
  assert.equal(all.length - left.length, 12);
  assert.ok(left.some(({ key }) => key === "Enter"));
});

test("a file's comments are said to the commands", () => {
  const at = (extension: ReturnType<typeof commentSigns>) =>
    EditorState.create({ doc: "a", extensions: [extension] }).languageDataAt("commentTokens", 0);
  assert.deepEqual(at(commentSigns({ line: "#", block: null })), [{ line: "#" }]);
  assert.deepEqual(at(commentSigns({ line: null, block: ["<!--", "-->"] })), [{ block: { open: "<!--", close: "-->" } }]);
  assert.deepEqual(at(commentSigns({ line: null, block: null })), []);
});
