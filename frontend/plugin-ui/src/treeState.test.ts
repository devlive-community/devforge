import assert from "node:assert/strict";
import { test } from "node:test";

import { keptTree } from "./treeState.ts";

test("a tree's kept state is read leniently", () => {
  assert.deepEqual(keptTree({ expanded: ["/p/src", 3, "/p/src/main"], selected: "/p/src/A.java" }), {
    expanded: ["/p/src", "/p/src/main"],
    selected: "/p/src/A.java",
  });
  assert.deepEqual(keptTree(null), { expanded: [], selected: null });
  assert.deepEqual(keptTree("nonsense"), { expanded: [], selected: null });
  assert.deepEqual(keptTree({ expanded: "x", selected: 1 }), { expanded: [], selected: null });
});
