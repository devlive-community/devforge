import assert from "node:assert/strict";
import { test } from "node:test";

import { insideOf } from "./agentFolder.ts";

test("a folder is told relative to the project it is in", () => {
  assert.equal(insideOf("/work/app", "/work/app/.claude/"), ".claude");
  assert.equal(insideOf("C:\\work\\app", "C:\\work\\app\\tools\\agent"), "tools/agent");
  assert.equal(insideOf("/work/app", "/work/app"), null);
  assert.equal(insideOf("/work/app", "/work/apple/.claude"), null);
});
