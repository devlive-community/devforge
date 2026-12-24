import assert from "node:assert/strict";
import { test } from "node:test";

import { countLevels, narrow, type FileProblems, type Level, type Severity } from "./list.ts";

const problem = (severity: Severity, message: string) => ({ line: 0, from: 0, to: 1, severity, message });
const files: FileProblems[] = [
  { path: "/p/b.xml", relative: "b.xml", problems: [problem("error", "Not closed"), problem("hint", "Could be shorter")] },
  { path: "/p/a.java", relative: "a.java", problems: [problem("warning", "Never used")] },
];
const all = new Set<Level>(["error", "warning", "info"]);
const shown = (levels: ReadonlySet<Level>, query: string) => narrow(files, levels, query, (p) => p.message ?? "").map((f) => [f.relative, f.problems.map((p) => p.message)]);

test("problems are counted, hints as information", () => {
  assert.deepEqual(countLevels(files), { error: 1, warning: 1, info: 1 });
});

test("the list is narrowed by level, words and file", () => {
  assert.deepEqual(shown(all, "").map(([name]) => name), ["a.java", "b.xml"]);
  assert.deepEqual(shown(new Set<Level>(["error"]), ""), [["b.xml", ["Not closed"]]]);
  assert.deepEqual(shown(all, "USED"), [["a.java", ["Never used"]]]);
  assert.deepEqual(shown(all, "b.x"), [["b.xml", ["Not closed", "Could be shorter"]]]);
});
