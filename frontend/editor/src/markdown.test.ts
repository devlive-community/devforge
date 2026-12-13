import assert from "node:assert/strict";
import { test } from "node:test";

import { displayPath, linkPath, renderMarkdown, separateHtmlBlocks } from "./markdown.ts";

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

test("markdown inside html blocks is read: javadoc's notes", () => {
  const html = renderMarkdown(
    '<dl class="notes">\n<dt>Since:</dt>\n<dd>1.5</dd>\n<dt>See Also:</dt>\n<dd>\n* [Serialized Form](../../serialized-form.html#x)\n</dd>\n</dl>',
  );
  assert.match(html, /<dt>\s*<p>Since:<\/p>\s*<\/dt>|<dt>\s*Since:\s*<\/dt>/);
  assert.match(html, /<ul>\s*<li><a href="..\/..\/serialized-form.html#x">Serialized Form<\/a><\/li>\s*<\/ul>/, "the list inside is a list");
  assert.doesNotMatch(html, /\* \[Serialized Form\]/);
});

test("code keeps its tags as written", () => {
  assert.equal(separateHtmlBlocks("`<p>` and\n```\n<div>x</div>\n```"), "`<p>` and\n```\n<div>x</div>\n```");
  assert.match(renderMarkdown("use `<li>` here"), /<code>&lt;li&gt;<\/code>/);
});

test("a kept server place reads as its uri, other paths as they are", () => {
  const uri = "jdt://contents/java.base/java.lang/String.class?=project/%5C/jrt-fs.jar#12";
  const kept = linkPath(uri) ?? "";
  assert.equal(displayPath(kept), "jdt://contents/java.base/java.lang/String.class");
  assert.equal(displayPath("/p/src/A.java"), "/p/src/A.java");
  assert.equal(displayPath("decompiled:///jar/libs/a.jar!/org/A.java"), "decompiled:///jar/libs/a.jar!/org/A.java");
});
