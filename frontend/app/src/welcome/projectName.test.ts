import assert from "node:assert/strict";
import { test } from "node:test";

import { projectName } from "./projectName.ts";

test("a project is named after the last part of its address", () => {
  assert.equal(projectName("https://example.com/team/shop.git"), "shop");
  assert.equal(projectName("git@example.com:shop.git "), "shop");
  assert.equal(projectName("https://example.com/team/shop/?tab=readme"), "shop");
  assert.equal(projectName("C:\\work\\shop\\"), "shop");
  assert.equal(projectName(""), "");
});
