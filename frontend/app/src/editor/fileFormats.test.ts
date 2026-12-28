import assert from "node:assert/strict";
import { test } from "node:test";

import { ENCODINGS, matching } from "./fileFormats.ts";

test("encodings are found whatever the dashes and case", () => {
  assert.equal(matching("").length, ENCODINGS.length);
  assert.deepEqual(matching("utf8").map((e) => e.name), ["UTF-8"]);
  assert.deepEqual(matching("shift jis").map((e) => e.name), ["Shift_JIS"]);
  assert.deepEqual(matching("简体").map((e) => e.name), ["GBK", "gb18030"]);
  assert.deepEqual(matching("klingon"), []);
});
