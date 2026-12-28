import assert from "node:assert/strict";
import { test } from "node:test";

import { SearchQuery } from "@codemirror/search";
import { EditorState } from "@codemirror/state";

import { placesOf } from "./searchBar.ts";

test("the places a query finds are counted up to a limit", () => {
  const state = EditorState.create({ doc: "One one\nbone (one\n" });
  const count = (config: ConstructorParameters<typeof SearchQuery>[0]) => placesOf(state, new SearchQuery(config)).places.length;
  assert.equal(count({ search: "one" }), 4);
  assert.equal(count({ search: "one", caseSensitive: true }), 3);
  assert.equal(count({ search: "one", wholeWord: true }), 3);
  assert.equal(count({ search: "^b?one", regexp: true }), 2);
  assert.equal(count({ search: "(", regexp: true }), 0, "not valid");
  assert.equal(count({ search: "" }), 0);
  const many = EditorState.create({ doc: "a".repeat(1500) });
  const { places, more } = placesOf(many, new SearchQuery({ search: "a" }));
  assert.deepEqual([places.length, more], [1000, true]);
  assert.equal(placesOf(EditorState.create({ doc: "a".repeat(1000) }), new SearchQuery({ search: "a" })).more, false);
});
