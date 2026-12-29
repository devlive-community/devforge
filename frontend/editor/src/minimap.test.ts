import assert from "node:assert/strict";
import { test } from "node:test";

import { columnsOf, placedMap } from "./minimap.ts";

test("a short file's map stays, a long one's moves with the text", () => {
  assert.deepEqual(placedMap(100, 600, 10, 29, 0.2), { scroll: 0, top: 30, size: 60 });
  // 1000 lines are 3000 high: at the end the map's end is in sight, with the mark at its end.
  assert.deepEqual(placedMap(1000, 600, 970, 999, 1), { scroll: 2400, top: 510, size: 90 });
  assert.deepEqual(placedMap(1, 600, 0, 0, 0), { scroll: 0, top: 0, size: 6 });
});

test("tabs go to the next stop", () => {
  assert.deepEqual(columnsOf("\ta\tb", 4), [0, 4, 5, 8, 9]);
  assert.equal(columnsOf("x".repeat(1000), 4).length, 101);
});
