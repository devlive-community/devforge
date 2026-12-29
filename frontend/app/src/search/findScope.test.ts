import assert from "node:assert/strict";
import { test } from "node:test";

import { buildIndex } from "../files/decorationIndex.ts";
import { scopeQuery } from "./findScope.ts";

test("a scope becomes the files and folders it stands for", () => {
  const index = buildIndex(
    new Map([
      [
        "git",
        [
          { path: "/w/b.txt", kind: "modified" as const },
          { path: "/w/gone.txt", kind: "deleted" as const },
          { path: "/w/new", kind: "untracked" as const, folder: true },
          { path: "/w/target", kind: "ignored" as const, folder: true },
        ],
      ],
    ]),
    "/w",
  );
  const from = { folder: " ", open: ["/w/b.txt", "/w/a.txt", "/w/b.txt"], index };
  assert.deepEqual(scopeQuery("project", from), {});
  assert.deepEqual(scopeQuery("open", from), { paths: ["/w/a.txt", "/w/b.txt"] });
  assert.deepEqual(scopeQuery("changed", from), { paths: ["/w/b.txt", "/w/new"] });
  assert.equal(scopeQuery("folder", from), null);
  assert.deepEqual(scopeQuery("folder", { ...from, folder: "/w/src" }), { directory: "/w/src" });
});
