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

test("two pictures are compared, one of which may be missing", () => {
  const picture = { type: "image/png", data: "iVBORw0KGgo=" };
  const request = { title: "a.png", left: { title: "", picture: null }, right: { title: "Now", picture } };
  assert.deepEqual(diffRequest(request), request);
  assert.equal(diffRequest({ left: { picture: null }, right: { picture: null } }), null);
  assert.equal(diffRequest({ left: { text: "a" }, right: { picture } }), null);
  assert.equal(diffRequest({ left: { picture }, right: { picture: { type: "text/html", data: "" } } }), null);
  assert.equal(diffRequest({ left: { picture }, right: { picture: { type: "image/png", data: '"onload' } } }), null);
});
