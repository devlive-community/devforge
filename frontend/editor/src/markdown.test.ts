import assert from "node:assert/strict";
import { test } from "node:test";

import { linkPath, renderMarkdown } from "./markdown.ts";

test("a server's markdown with javadoc html renders as html", () => {
  const html = renderMarkdown(
    "The class [`String`](jdt://contents/java.base/java.lang/String.class?=x%5C/y) is <b>final</b>.<br>Since 1.0\n\n" +
      '> \n> ```\n> String str = "abc";\n> ```\n\n' +
      "* one\n* two",
  );
  assert.match(
    html,
    /<a href="jdt:\/\/contents\/java\.base\/java\.lang\/String\.class\?=x%5C\/y"><code>String<\/code><\/a>/,
    "the link kept as written",
  );
  assert.match(html, /<b>final<\/b>\.<br>Since 1\.0/, "html passes through");
  assert.match(
    html,
    /<blockquote>\s*<pre><code>String str = &quot;abc&quot;;\n<\/code><\/pre>\s*<\/blockquote>/,
    "a quoted fence is code",
  );
  assert.match(html, /<ul>\s*<li>one<\/li>\s*<li>two<\/li>\s*<\/ul>/);
});

test("links that run code are not links", () => {
  assert.doesNotMatch(renderMarkdown("[x](javascript:alert(1))"), /<a /);
  assert.match(
    renderMarkdown("[x](file:///p/A.java)"),
    /<a href="file:\/\/\/p\/A\.java">/,
  );
});

test("links go where the IDE opens them: files and a server's own places", () => {
  assert.equal(linkPath("https://docs.oracle.com"), null);
  assert.equal(linkPath("file:///p/a%20b/A.java"), "/p/a b/A.java");
  const jdt = "jdt://contents/java.base/java.lang/String.class?=demo/%5C/x";
  const path = linkPath(jdt);
  assert.ok(
    path?.startsWith("jdt:///jdt%3A%2F%2Fcontents%2Fjava.base"),
    path ?? "",
  );
  assert.ok(path?.endsWith("/String.java"));
  assert.equal(path?.split("/").length, 5, "the URI is one segment");
});
