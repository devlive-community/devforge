import assert from "node:assert/strict";
import { test } from "node:test";

import { type Detected, pathStatus } from "./paths.ts";

const found = (given: Partial<Detected>): Detected => ({ choices: [], uses: null, downloads: false, ...given });

test("a path setting says what is used", () => {
  const choices = [
    { value: "/a/go", detail: null },
    { value: "/b/go", detail: null },
  ];
  assert.deepEqual(pathStatus("", null), { kind: "looking", path: "" });
  assert.deepEqual(pathStatus("", found({ choices })), { kind: "found", path: "/a/go" });
  assert.deepEqual(pathStatus("", found({})), { kind: "none", path: "" });
  assert.deepEqual(pathStatus(" ", found({ downloads: true })), { kind: "downloads", path: "" });
  assert.deepEqual(pathStatus("/c", found({ choices, uses: "/c/bin/go" })), { kind: "uses", path: "/c/bin/go" });
  assert.deepEqual(pathStatus("/gone", found({ choices })), { kind: "missing", path: "/gone" });
});
