import assert from "node:assert/strict";
import { test } from "node:test";

import { EditorSelection, EditorState, type TransactionSpec, Transaction } from "@codemirror/state";
import type { EditorView } from "@codemirror/view";

import { commentSigns } from "./lines.ts";
import { joinLines, nextStyle, otherCase, sortLines, uniqueLines, words } from "./textTools.ts";

/** Runs `command` on `doc`, `[` and `]` around what is selected or `|` at the cursor. */
function run(command: (view: EditorView) => boolean, marked: string): string {
  const from = marked.search(/[[|]/);
  const doc = marked.replace(/[[\]|]/g, "");
  const to = marked.includes("]") ? marked.indexOf("]") - 1 : from;
  let state = EditorState.create({ doc, selection: EditorSelection.range(from, to), extensions: [commentSigns({ line: "//", block: null })] });
  const view = {
    get state() {
      return state;
    },
    dispatch(spec: TransactionSpec | Transaction) {
      state = (spec instanceof Transaction ? spec : state.update(spec)).state;
    },
  };
  command(view as unknown as EditorView);
  return state.doc.toString();
}

test("selected lines are sorted, a second time the other way", () => {
  assert.equal(run(sortLines, "x\n[b\nC\na]\ny"), "x\na\nb\nC\ny");
  assert.equal(run(sortLines, "[a\nb\nC]"), "C\nb\na");
  // Up to the start of a line does not take that line in.
  assert.equal(run(sortLines, "[b\na\n]0"), "a\nb\n0");
});

test("without a selection it is the whole file, its last line end staying", () => {
  assert.equal(run(sortLines, "b|\na\n"), "a\nb\n");
  assert.equal(run(uniqueLines, "|a\n\nb\na\n\nb\n"), "a\n\nb\n\n");
});

test("lines are joined with a space, a comment losing its second sign", () => {
  assert.equal(run(joinLines, "foo(|a,  \n    b);\nc"), "foo(a, b);\nc");
  assert.equal(run(joinLines, "[a\nb\nc]\nd"), "a b c\nd");
  assert.equal(run(joinLines, "// on|e\n  // two"), "// one two");
  assert.equal(run(joinLines, "a|\n\nb"), "a\nb");
  assert.equal(run(joinLines, "|\n  b"), "  b");
  assert.equal(run(joinLines, "last|"), "last");
});

test("a case is switched", () => {
  assert.equal(otherCase("Some"), "SOME");
  assert.equal(otherCase("SOME"), "some");
});

test("a name goes through the styles and back", () => {
  assert.deepEqual(words("parseHTMLText2"), ["parse", "html", "text2"]);
  const seen = ["userId"];
  for (let i = 0; i < 5; i++) seen.push(nextStyle(seen.at(-1) ?? ""));
  assert.deepEqual(seen, ["userId", "UserId", "user_id", "USER_ID", "user-id", "userId"]);
  assert.equal(nextStyle("_userId"), "_UserId");
  assert.deepEqual(["name", "Name", "NAME"].map(nextStyle), ["Name", "NAME", "name"]);
  assert.equal(nextStyle("a b"), "a b");
});
