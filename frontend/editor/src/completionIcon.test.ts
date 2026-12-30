import assert from "node:assert/strict";
import { test } from "node:test";

import { fileNamed } from "./completionIcon.ts";

test("a completion's file is known by its name alone", () => {
  assert.equal(fileNamed({ label: "maps", displayLabel: "web/maps/", type: "folder" }), "maps");
  assert.equal(fileNamed({ label: "package.json", type: "file" }), "package.json");
  assert.equal(fileNamed({ label: "*.map", type: "file" }), "*.map");
  assert.equal(fileNamed({ label: "file", type: "variable" }), null);
});
