import assert from "node:assert/strict";
import { test } from "node:test";

import { chosen, isWhole, typedAt, type Candidate } from "./mentionModel.ts";

const at = (text: string) => typedAt(text, text.length);

test("the mention the cursor is in is found", () => {
  assert.deepEqual(at("@"), { from: 0, to: 1, mention: null, query: "" });
  assert.deepEqual(at("看看@Main"), { from: 2, to: 7, mention: null, query: "Main" });
  assert.deepEqual(at("see @file:src/a.rs"), { from: 4, to: 18, mention: "file", query: "src/a.rs" });
  assert.deepEqual(at("@symbol："), { from: 0, to: 8, mention: "symbol", query: "" });
  for (const text of ["me@example", "@file:a.rs ", "a/@b", "no mention", "@@x"]) assert.equal(at(text), null, text);
  assert.deepEqual(typedAt("@fi and more", 3), { from: 0, to: 3, mention: null, query: "fi" });
});

test("a candidate takes the place of what was typed", () => {
  const file: Candidate = { kind: "file", label: "a.rs", detail: "src", text: "@file:src/a.rs", open: false };
  const kind: Candidate = { kind: "mention", label: "@file", detail: "File", text: "@file:", open: true };
  const put = (text: string, cursor: number, candidate: Candidate) => {
    const typed = typedAt(text, cursor);
    assert.ok(typed);
    return chosen(text, typed, candidate);
  };
  assert.deepEqual(put("see @a", 6, file), { text: "see @file:src/a.rs ", at: 19 });
  assert.deepEqual(put("see @a now", 6, file), { text: "see @file:src/a.rs now", at: 18 });
  assert.deepEqual(put("@fi", 3, kind), { text: "@file:", at: 6 });
  const typed = at("@file:src/a.rs");
  assert.ok(typed && isWhole("@file:src/a.rs", typed, file) && !isWhole("@file:", typed, kind));
});
