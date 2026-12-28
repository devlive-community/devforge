import assert from "node:assert/strict";
import { test } from "node:test";

import {
  dedentIndentedBlocks,
  headingName,
  renderDocumentMarkdown,
  displayPath,
  encodeHalfEncodedParens,
  linkPath,
  renderMarkdown,
  renderModelMarkdown,
  separateHtmlBlocks,
} from "./markdown.ts";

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

// What JDT LS writes for a JDK class whose documentation it reads from the web: what a <dd>
// holds is indented.
const NOTES =
  "Implementation Note:  \n" +
  "The implementation is left to\n" +
  "    the discretion of a Java compiler, see `javac`.  \n" +
  "\n" +
  "See *Java Language Specification*:  \n" +
  "\n" +
  "    [15.18.1 String Concatenation Operator +](https://docs.oracle.com/javase/specs/jls/se25/html/jls-15.html#jls-15.18.1)  \n" +
  "\n" +
  "See Also:  \n" +
  "\n" +
  "    * [`Object.toString()`](Object.html#toString%28))\n" +
  '    * [`StringBuffer`](StringBuffer.html "class in java.lang")\n' +
  "    * [Serialized Form](../../../serialized-form.html#java.lang.String)";

test("indented notes of a server's documentation are read as markdown", () => {
  const html = renderMarkdown(NOTES);
  assert.doesNotMatch(html, /<pre>/, "no code block");
  assert.match(
    html,
    /<a href="https:\/\/docs\.oracle\.com\/javase\/specs\/jls\/se25\/html\/jls-15\.html#jls-15\.18\.1">15\.18\.1 String Concatenation Operator \+<\/a>/,
  );
  assert.match(
    html,
    /<li><a href="Object\.html#toString%28%29"><code>Object\.toString\(\)<\/code><\/a><\/li>/,
    "a half-encoded anchor is one link",
  );
  assert.match(
    html,
    /<li><a href="StringBuffer\.html" title="class in java\.lang"><code>StringBuffer<\/code><\/a><\/li>/,
  );
  assert.match(html, /<li><a href="..\/..\/..\/serialized-form\.html#java\.lang\.String">Serialized Form<\/a><\/li>/);
  assert.match(html, /the discretion of a Java compiler, see <code>javac<\/code>/, "a paragraph's indented lines stay in it");
});

test("fences, lists and paragraphs keep their indentation", () => {
  const fenced = "```\n\n    int x;\n```";
  assert.equal(dedentIndentedBlocks(fenced), fenced);
  const list = "* item\n\n    more of the item";
  assert.equal(dedentIndentedBlocks(list), list);
  const paragraph = "text\n    continued";
  assert.equal(dedentIndentedBlocks(paragraph), paragraph);
  assert.equal(dedentIndentedBlocks("a\n\n      x\n    y"), "a\n\n  x\ny");
});

test("only a half-encoded link target is repaired", () => {
  assert.equal(encodeHalfEncodedParens("[a](A.html#m%28))"), "[a](A.html#m%28%29)");
  assert.equal(encodeHalfEncodedParens("[a](A.html#m%28int%29)"), "[a](A.html#m%28int%29)");
  assert.equal(encodeHalfEncodedParens("f(x%28) and (y)"), "f(x%28) and (y)");
});

test("a model's answer is read as markdown, its html shown as text", () => {
  const html = renderModelMarkdown(
    "## Notes\n\n- **one**\n- `two`\n\n<script>alert(1)</script> see https://example.com",
  );
  assert.match(html, /<h2>Notes<\/h2>/);
  assert.match(html, /<li><strong>one<\/strong><\/li>/);
  assert.match(html, /<code>two<\/code>/);
  assert.match(html, /&lt;script&gt;alert\(1\)&lt;\/script&gt;/);
  assert.doesNotMatch(html, /<script>/);
  assert.match(html, /<a href="https:\/\/example.com">https:\/\/example.com<\/a>/);
  assert.doesNotMatch(renderModelMarkdown("[x](javascript:alert(1))"), /href=/);
});

test("a document's blocks know their lines, and its headings their names", () => {
  const html = renderDocumentMarkdown("# Hello, `World`!\n\ntext\n\n## Hello World\n\n- [ ] open\n- [x] done\n\n<b>bold</b> https://example.com");
  assert.match(html, /<h1 data-line="0" id="hello-world">/);
  assert.match(html, /<p data-line="2">text/);
  assert.match(html, /<h2 data-line="4" id="hello-world-1">/);
  assert.match(html, /\u2610 open/);
  assert.match(html, /\u2611 done/);
  assert.match(html, /<b>bold<\/b> <a href="https:\/\/example.com">/);
  assert.equal(headingName("快速 上手 (v2)"), "快速-上手-v2");
});

test("a block of code says its language", () => {
  assert.match(renderDocumentMarkdown("```Mermaid theme=x\nA\n```"), /<code [^>]*data-language="mermaid"/);
  assert.match(renderModelMarkdown("```mermaid\nA\n```"), /<code [^>]*data-language="mermaid"/);
  assert.doesNotMatch(renderModelMarkdown("```\nA\n```"), /data-language/);
});
