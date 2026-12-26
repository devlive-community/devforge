import assert from "node:assert/strict";
import { test } from "node:test";

import { indentedWithTabs } from "./indentation.ts";

test("a file goes on with the indentation it has", () => {
  assert.equal(indentedWithTabs("all:\n\techo a\n\techo b\n"), true);
  assert.equal(indentedWithTabs("if a:\n    b\n    c\n\td\n"), false);
  assert.equal(indentedWithTabs("/**\n * text\n */\n\tint a;\n"), true);
  assert.equal(indentedWithTabs("nothing\n"), false);
  assert.equal(indentedWithTabs(""), false);
});
