import assert from "node:assert/strict";
import { test } from "node:test";

import { EMPTY_DRAFT, apply, draftBlocks, mentionsOf, questionText, type Delta } from "./model.ts";

test("deltas build the answer in block order", () => {
  const deltas: Delta[] = [
    { type: "start", model: "m" },
    { type: "thinking", index: 0, text: "hmm" },
    { type: "blockEnd", index: 0 },
    { type: "text", index: 1, text: "Hel" },
    { type: "text", index: 1, text: "lo" },
    { type: "toolUseStart", index: 2, id: "t", name: "read" },
    { type: "toolInput", index: 2, json: "{}" },
  ];
  const draft = deltas.reduce(apply, EMPTY_DRAFT);
  assert.equal(draft.model, "m");
  assert.deepEqual(draftBlocks(draft), [
    { type: "thinking", text: "hmm" },
    { type: "text", text: "Hello" },
    { type: "toolUse", id: "", name: "read", input: "{}" },
  ]);
  const fell = apply(draft, { type: "fallback", index: 2, from: "m", to: "n" });
  assert.equal(fell.model, "n");
  assert.equal(fell.fellBackFrom, "m");
  assert.deepEqual(draftBlocks(fell), [{ type: "text", text: "Hello" }]);
});

test("mentions are read from the question", () => {
  const known = ["file", "symbol", "selection"];
  assert.deepEqual(mentionsOf("look at @file:src/a.rs:3-9 and @selection, not me@file or @web:x", known), [
    { mention: "file", argument: "src/a.rs:3-9" },
    { mention: "selection" },
  ]);
  // Written with a space, or a Chinese colon.
  assert.deepEqual(mentionsOf("@file docker-compose.yml 完善吗", known), [{ mention: "file", after: "docker-compose.yml 完善吗" }]);
  assert.deepEqual(mentionsOf("@file: a.yml @symbol Foo\n@file", known), [
    { mention: "file", after: "a.yml" },
    { mention: "symbol", after: "Foo" },
    { mention: "file" },
  ]);
  assert.deepEqual(mentionsOf("@file：a.yml，好吗", known), [{ mention: "file", argument: "a.yml" }]);
  assert.deepEqual(mentionsOf("@symbol:Foo", known), [{ mention: "symbol", argument: "Foo" }]);
  // After Chinese text or punctuation, with no space; closing punctuation left out.
  assert.deepEqual(mentionsOf("解释这段代码的作用。@selection", known), [{ mention: "selection" }]);
  assert.deepEqual(mentionsOf("看看@file:src/a.rs，再说", known), [{ mention: "file", argument: "src/a.rs" }]);
  assert.deepEqual(mentionsOf("(@selection) and a/b@file", known), [{ mention: "selection" }]);
});

test("the question is shown without its context", () => {
  assert.equal(
    questionText([
      { type: "text", text: '<context kind="file" title="a">\nx\n</context>\n' },
      { type: "text", text: "why?" },
    ]),
    "why?",
  );
});
