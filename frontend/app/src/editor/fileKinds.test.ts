import assert from "node:assert/strict";
import { test } from "node:test";

import { kindOf, treatedPath, wayFor, waysOf } from "./fileKinds.ts";

test("a kind is an ending or a whole name", () => {
  for (const [path, kind] of [["/p/a.A", ".a"], ["C:\\p\\a.tar.gz", ".gz"], ["/p.d/LICENSE", "license"], ["/p/.env", ".env"]] as const)
    assert.equal(kindOf(path), kind);
});

test("a file is told by what the user chose for its kind", () => {
  const ways = { ".A": ".json", ".b": "text", ".c": "bytes", ".d": "system", odd: 3 };
  assert.equal(wayFor(ways, "/p/x.a"), ".json");
  assert.equal(wayFor(ways, "/p/x.z"), null);
  assert.equal(treatedPath(ways, "/p.q/x.a"), "/p.q/x.json");
  assert.equal(treatedPath(ways, "/p/x.b"), "/p/x.txt");
  assert.equal(treatedPath(ways, "/p/x.c"), "");
  assert.equal(treatedPath(ways, "/p/x.d"), "/p/x.d");
  assert.deepEqual(Object.keys(waysOf(ways)), [".A", ".b", ".c", ".d"]);
  assert.deepEqual(waysOf([1]), {});
});
