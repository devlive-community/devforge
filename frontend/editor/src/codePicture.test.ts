import assert from "node:assert/strict";
import { test } from "node:test";

import { commonIndent, untabbed, wrapped } from "./codePicture.ts";

test("the indentation all lines share is found, empty lines aside", () => {
  assert.equal(commonIndent(["    a", "", "      b", "  "]), 4);
  assert.equal(commonIndent(["", " "]), 0);
});

test("tabs become the spaces up to the next stop", () => {
  assert.equal(untabbed("\ta\tb", 0, 4), "    a   b");
  assert.equal(untabbed("\tb", 5, 4), "   b");
});

test("long lines go on in further rows, with their colors", () => {
  const parts = [{ text: "abc", color: 1 }, { text: "defg", color: 2 }];
  assert.deepEqual(wrapped(parts, 4), [
    [{ text: "abc", color: 1 }, { text: "d", color: 2 }],
    [{ text: "efg", color: 2 }],
  ]);
  assert.deepEqual(wrapped([], 4), [[]]);
});
