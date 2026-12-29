import assert from "node:assert/strict";
import { test } from "node:test";

import { kindOf, lasting, sizeOf } from "../ui/media/kinds.js";

test("files are played as what their names say", () => {
  assert.equal(kindOf("a.b.MP3"), "audio/mpeg");
  assert.equal(kindOf("clip.webm"), "video/webm");
});

test("lengths and sizes are written shortly", () => {
  assert.deepEqual([0, 65, 3605].map(lasting), ["0:00", "1:05", "1:00:05"]);
  assert.deepEqual([512, 40960, 3 * 1024 * 1024].map(sizeOf), ["0.5 KB", "40 KB", "3.0 MB"]);
});
