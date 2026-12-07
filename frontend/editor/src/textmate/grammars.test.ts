// The grammars of the official grammar plugin (plugins/textmate), tokenized for real.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

import { styleOf } from "./styles.ts";
import { Registry, type RawGrammar } from "./tokenizer.ts";

const dir = new URL("../../../../plugins/textmate/grammars/", import.meta.url);
const load = (name: string) => JSON.parse(readFileSync(new URL(`${name}.tmLanguage.json`, dir), "utf8")) as RawGrammar;

const registry = new Registry((pattern, reason) => assert.fail(`${pattern}: ${String(reason)}`));
for (const name of ["java", "json", "xml", "properties", "yaml"]) registry.add(load(name));

/** `text` tokenized, as `piece:style` for every styled token. */
function styled(scope: string, text: string): string[] {
  let state = registry.initial(scope);
  assert.ok(state, scope);
  const out: string[] = [];
  for (const line of text.split("\n")) {
    const result = registry.tokenizeLine(line, state);
    for (const token of result.tokens) {
      const style = styleOf(token.scopes);
      if (style) out.push(`${line.slice(token.start, token.end)}:${style}`);
    }
    state = result.state;
  }
  return out;
}

test("java", () => {
  const out = styled(
    "source.java",
    [
      "package demo;",
      "/** Docs @since 1 */",
      "@Service",
      "public final class Shop<T> extends Base {",
      '  private static final int MAX_SIZE = 0x1F_FF; // max',
      '  String name = "a\\tb";',
      "  void run() { if (ok) return helper(MAX_SIZE, 1.5e3); }",
      '  String block = """',
      "    text",
      '    """;',
      "}",
    ].join("\n"),
  );
  for (const expected of [
    "package:keyword",
    "/** Docs :comment",
    "@since:keyword",
    "@:annotation",
    "Service:annotation",
    "public:modifier",
    "final:modifier",
    "class:keyword",
    "Shop:type",
    "extends:modifier",
    "Base:type",
    "int:keyword",
    "MAX_SIZE:constant",
    "0x1F_FF:number",
    "// max:comment",
    "String:type",
    '"a:string',
    "\\t:string",
    "void:keyword",
    "run:function",
    "if:keyword",
    "helper:function",
    "1.5e3:number",
    "    text:string",
  ]) {
    assert.ok(out.includes(expected), `${expected} in ${out.join(" | ")}`);
  }
});

test("json", () => {
  assert.deepEqual(styled("source.json", '{"name": "x", "n": -1.5e2, "ok": true, // c\n"v": null}'), [
    '"name":property',
    '"x":string',
    '"n":property',
    "-1.5e2:number",
    '"ok":property',
    "true:constant",
    "// c:comment",
    '"v":property',
    "null:constant",
  ]);
});

test("xml", () => {
  const out = styled(
    "text.xml",
    '<?xml version="1.0"?>\n<!-- note -->\n<project xmlns="urn:x">\n  <name>a &amp; b</name>\n</project>',
  );
  for (const expected of [
    "xml:keyword",
    "version:property",
    '"1.0":string',
    "<!-- note -->:comment",
    "project:keyword",
    "xmlns:property",
    "name:keyword",
    "&amp;:constant",
  ]) {
    assert.ok(out.includes(expected), `${expected} in ${out.join(" | ")}`);
  }
});

test("properties and yaml", () => {
  assert.deepEqual(styled("source.properties", "# comment\nserver.port=8080\nname : value"), [
    "# comment:comment",
    "server.port:property",
    "8080:string",
    "name:property",
    "value:string",
  ]);
  assert.deepEqual(styled("source.yaml", "server:\n  port: 8080 # p\n  ssl: true\n  name: 'x'"), [
    "server:property",
    "port:property",
    "8080:number",
    "# p:comment",
    "ssl:property",
    "true:constant",
    "name:property",
    "'x':string",
  ]);
});

test("a hundred thousand lines of java tokenize quickly", () => {
  const lines = [
    "  /** Adds the two. */",
    "  public static int add(int a, int b) { return a + b; } // sum",
    '  private final String label = "value";',
    "  @Override public String toString() { return label + MAX; }",
  ];
  let state = registry.initial("source.java");
  assert.ok(state);
  const start = performance.now();
  for (let i = 0; i < 100_000; i += 1) {
    state = registry.tokenizeLine(lines[i % lines.length] as string, state).state;
  }
  const elapsed = performance.now() - start;
  // Generous: the editor only tokenizes what is on screen first; this guards against regressions.
  assert.ok(elapsed < 5000, `took ${Math.round(elapsed)} ms`);
  console.log(`100k java lines: ${Math.round(elapsed)} ms`);
});
