import assert from "node:assert/strict";
import { test } from "node:test";

import { coverageRows, shareOf } from "./coverage.ts";

test("a line that ran in part counts as run, and 100 means every line", () => {
  assert.deepEqual(shareOf([{ path: "a", covered: 198, partly: 1, missed: 1 }]), { ran: 199, lines: 200, percent: 99 });
  assert.deepEqual(shareOf([]), { ran: 0, lines: 0, percent: 0 });
});

test("files the run reached come first, then those that miss the most, without the folders all share", () => {
  const rows = coverageRows([
    { path: "/p/src/a/A.java", covered: 5, partly: 0, missed: 0 },
    { path: "/p/src/a/b/B.java", covered: 0, partly: 0, missed: 3 },
    { path: "/p/src/a/C.java", covered: 0, partly: 0, missed: 9 },
  ]);
  assert.deepEqual(
    rows.map((row) => [row.name, row.folder]),
    [
      ["A.java", ""],
      ["C.java", ""],
      ["B.java", "b"],
    ],
  );
  assert.equal(coverageRows([{ path: "/p/A.java", covered: 1, partly: 0, missed: 0 }])[0]?.folder, "");
});
