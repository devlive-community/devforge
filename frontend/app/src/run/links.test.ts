import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

import { PLAIN, type Piece } from "./ansi.ts";
import { compile, cut, finder, linksOfLine, pathsOfLine, type Link } from "./links.ts";

/** The patterns the plugins of the repository declare. */
function declared(plugin: string, count = 1): RegExp[] {
  const manifest = readFileSync(new URL(`../../../../plugins/${plugin}/plugin.toml`, import.meta.url), "utf8");
  const patterns = [...manifest.matchAll(/^pattern = '(.*)'$/gm)].map((m) => m[1] ?? "");
  assert.equal(patterns.length, count, plugin);
  const filters = compile(patterns);
  assert.equal(filters.length, count, plugin);
  return filters;
}

const shown = (line: string, links: Link[]) =>
  links.map(({ start, end, target }) =>
    target.kind === "url" ? [line.slice(start, end), target.url] : [line.slice(start, end), target.place.package, target.place.file, target.line, target.column],
  );

test("the frames of a stack trace are linked", () => {
  const filters = declared("jvm");
  const cases: [string, unknown[][]][] = [
    ["\tat com.example.Main.run(Main.java:12)", [["Main.java:12", "com.example.", "Main.java", 12, 1]]],
    ["\tat com.example.Main$Inner.lambda$run$0(Main.java:7) ~[classes/:na]", [["Main.java:7", "com.example.", "Main.java", 7, 1]]],
    ["\tat Main.<init>(Main.java:3)", [["Main.java:3", "", "Main.java", 3, 1]]],
    ["    at java.base/java.util.ArrayList.get(ArrayList.java:427)", [["ArrayList.java:427", "java.util.", "ArrayList.java", 427, 1]]],
    ["\tat app//org.sample.T.t(T.kt:5)", [["T.kt:5", "org.sample.", "T.kt", 5, 1]]],
    ["\tat java.lang.reflect.Method.invoke(Native Method)", []],
    ["at the end (see notes.txt:3)", []],
  ];
  for (const [line, expected] of cases) assert.deepEqual(shown(line, linksOfLine(line, filters)), expected, line);
});

test("compiler errors are linked", () => {
  const maven = "[ERROR] /p/a b/src/Main.java:[12,5] cannot find symbol";
  assert.deepEqual(shown(maven, linksOfLine(maven, declared("maven"))), [["/p/a b/src/Main.java:[12,5]", null, "/p/a b/src/Main.java", 12, 5]]);
  const gradle = "C:\\p\\src\\Main.java:9: error: ';' expected";
  assert.deepEqual(shown(gradle, linksOfLine(gradle, declared("gradle", 2))), [["C:\\p\\src\\Main.java:9", null, "C:\\p\\src\\Main.java", 9, 1]]);
});

test("web addresses are linked without the sentence around them", () => {
  const line = "See (http://localhost:8080/a?b=1), https://x.dev/w_(y). Done http://";
  assert.deepEqual(shown(line, linksOfLine(line, [])), [
    ["http://localhost:8080/a?b=1", "http://localhost:8080/a?b=1"],
    ["https://x.dev/w_(y)", "https://x.dev/w_(y)"],
  ]);
});

test("a pattern the page cannot read is left out", () => {
  assert.equal(compile(["(", "(?<file>a)"]).length, 1);
});

test("links are found across pieces and stay where they are as output grows", () => {
  const find = finder(declared("jvm"));
  const red = { ...PLAIN, fg: 1 };
  const pieces: Piece[] = [
    { text: "one\n\tat a.B.c(B.java:1)\n\tat a.B.d(B.ja", style: PLAIN },
    { text: "va:2)", style: red },
    { text: "\nend\n", style: PLAIN },
  ];
  const text = pieces.map((p) => p.text).join("");
  const spans = (links: Link[]) => links.map((l) => text.slice(l.start, l.end));
  assert.deepEqual(spans(find(pieces.slice(0, 2))), ["B.java:1", "B.java:2"]);
  assert.deepEqual(spans(find(pieces)), ["B.java:1", "B.java:2"]);

  const parts = cut(pieces, find(pieces));
  assert.equal(parts.map((p) => p.text).join(""), text);
  assert.deepEqual(
    parts.filter((p) => p.target).map((p) => [p.text, p.style.fg]),
    [
      ["B.java:1", null],
      ["B.ja", null],
      ["va:2", 1],
    ],
  );
  assert.deepEqual(cut(pieces, []).map((p) => p.text), pieces.map((p) => p.text));
});

test("paths of any program are found, apart from other links", () => {
  const paths = (line: string) =>
    pathsOfLine(line, linksOfLine(line, [])).map(({ start, end, target }) =>
      target.kind === "place" ? [line.slice(start, end), target.place.file, target.line, target.column, target.place.near ?? false] : [],
    );
  assert.deepEqual(paths("\tmodified:   src/main/App.java"), [["src/main/App.java", "src/main/App.java", 1, 1, false]]);
  assert.deepEqual(paths("./a.ts:3:5 - error, see ../b/c.ts(7,2)."), [
    ["./a.ts:3:5", "./a.ts", 3, 5, false],
    ["../b/c.ts(7,2)", "../b/c.ts", 7, 2, false],
  ]);
  assert.deepEqual(paths("/etc/hosts and C:\\p\\a.txt:4"), [
    ["/etc/hosts", "/etc/hosts", 1, 1, false],
    ["C:\\p\\a.txt:4", "C:\\p\\a.txt", 4, 1, false],
  ]);
  // Names are looked for right there; the end of a sentence is not part of one.
  assert.deepEqual(paths("Dockerfile  README.md  \u8bf4\u660e.txt. done"), [
    ["Dockerfile", "Dockerfile", 1, 1, true],
    ["README.md", "README.md", 1, 1, true],
    ["\u8bf4\u660e.txt", "\u8bf4\u660e.txt", 1, 1, true],
  ]);
  assert.deepEqual(paths("see https://example.org/a.txt or 1.2 at 10:30"), [["10:30", "10", 30, 1, true]]);
});
