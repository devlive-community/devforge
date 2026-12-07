import assert from "node:assert/strict";
import { test } from "node:test";

import { parseInline, parseMarkdown } from "./markdown.ts";

test("parses blocks", () => {
  const blocks = parseMarkdown("# Title\n\nFirst line\nsame paragraph\n\n- one\n- two\n1. a\n\n```\ncode <b>\n```");
  assert.deepEqual(
    blocks.map((b) => b.kind),
    ["heading", "paragraph", "list", "list", "code"],
  );
  assert.deepEqual(blocks[1], { kind: "paragraph", children: [{ kind: "text", text: "First line same paragraph" }] });
  assert.equal(blocks[2]?.kind === "list" && blocks[2].items.length, 2);
  assert.equal(blocks[3]?.kind === "list" && blocks[3].ordered, true);
  assert.deepEqual(blocks[4], { kind: "code", text: "code <b>" });
});

test("parses inline marks and keeps only safe links", () => {
  assert.deepEqual(parseInline("Run `mvn` **now**, *see* [docs](https://x.org) or [bad](javascript:alert(1))"), [
    { kind: "text", text: "Run " },
    { kind: "code", text: "mvn" },
    { kind: "text", text: " " },
    { kind: "strong", children: [{ kind: "text", text: "now" }] },
    { kind: "text", text: ", " },
    { kind: "emphasis", children: [{ kind: "text", text: "see" }] },
    { kind: "text", text: " " },
    { kind: "link", href: "https://x.org", children: [{ kind: "text", text: "docs" }] },
    { kind: "text", text: " or bad)" },
  ]);
  assert.deepEqual(parseInline("a * b"), [{ kind: "text", text: "a * b" }]);
});
