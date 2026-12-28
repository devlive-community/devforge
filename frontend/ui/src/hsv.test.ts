import assert from "node:assert/strict";
import { test } from "node:test";

import { toHsv, toRgb } from "./hsv.ts";

test("a color comes back as it went", () => {
  for (const [r, g, b] of [[255, 0, 0], [0, 255, 0], [0, 0, 255], [18, 171, 52], [250, 128, 114], [0, 0, 0], [255, 255, 255], [90, 90, 91], [200, 10, 190]] as const)
    assert.deepEqual(toRgb(toHsv({ r, g, b })), { r, g, b });
  assert.deepEqual(toHsv({ r: 0, g: 255, b: 255 }), { h: 180, s: 1, v: 1 });
});
