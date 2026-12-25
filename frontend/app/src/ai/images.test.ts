import assert from "node:assert/strict";
import { test } from "node:test";

import { fitted, urlOf } from "./images.ts";

test("a picture is drawn no larger than a model looks at", () => {
  assert.deepEqual(fitted(800, 600), { width: 800, height: 600 });
  assert.deepEqual(fitted(3136, 1000), { width: 1568, height: 500 });
  assert.deepEqual(fitted(1, 100_000), { width: 1, height: 1568 });
  assert.equal(urlOf({ mediaType: "image/png", data: "AA" }), "data:image/png;base64,AA");
});
