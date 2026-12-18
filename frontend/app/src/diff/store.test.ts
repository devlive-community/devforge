import assert from "node:assert/strict";
import { test } from "node:test";

import { diffRequest } from "./store.ts";

test("a comparison needs the text of both sides", () => {
  assert.equal(diffRequest(null), null);
  assert.equal(diffRequest({ left: { text: "a" } }), null);
  assert.equal(diffRequest({ left: { text: "a" }, right: { title: "x" } }), null);
});

test("titles default to empty", () => {
  assert.deepEqual(diffRequest({ left: { text: "a" }, right: { text: "b", title: "Now" } }), {
    title: "",
    left: { title: "", text: "a" },
    right: { title: "Now", text: "b" },
  });
});
