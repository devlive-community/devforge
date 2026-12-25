// The grammars of the official grammar plugin (plugins/textmate), tokenized for real.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

import { styleOf } from "./styles.ts";
import { Registry, type RawGrammar } from "./tokenizer.ts";

const dir = new URL("../../../../plugins/textmate/grammars/", import.meta.url);
const load = (name: string) => JSON.parse(readFileSync(new URL(`${name}.tmLanguage.json`, dir), "utf8")) as RawGrammar;

const registry = new Registry((pattern, reason) => assert.fail(`${pattern}: ${String(reason)}`));
for (const name of ["java", "json", "xml", "properties", "yaml", "groovy", "kotlin", "js", "ts", "tsx", "markdown", "css", "scss", "less", "html", "vue", "python", "go", "gomod", "rust", "c", "cpp", "cmake"]) registry.add(load(name));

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

test("groovy build scripts", () => {
  const out = styled(
    "source.groovy",
    [
      "plugins { id 'java' }",
      "def version = \"1.${minor}\" // v",
      "dependencies {",
      "    implementation 'com.google.guava:guava:33.4.0-jre'",
      '    testImplementation "org.junit:junit-bom:$junit"',
      "}",
      "tasks.register('hello') { doLast { println 42 } }",
    ].join("\n"),
  );
  for (const expected of [
    "plugins:function",
    "id:function",
    "'java':string",
    "def:modifier",
    "${:keyword",
    "}:keyword",
    "// v:comment",
    "dependencies:function",
    "implementation:function",
    "'com.google.guava:guava:33.4.0-jre':string",
    "$:keyword",
    "register:function",
    "42:number",
  ]) {
    assert.ok(out.includes(expected), `${expected} in ${out.join(" | ")}`);
  }
  // Code in a string is plain.
  assert.ok(!out.some((piece) => piece.startsWith("minor") || piece.startsWith("junit")), out.join(" | "));
});

test("kotlin build scripts", () => {
  const out = styled(
    "source.kotlin",
    [
      "plugins { `java-library` }",
      'val junit: String = "5.11"',
      "dependencies {",
      '    implementation("com.google.guava:guava:${libs.versions.guava}") // g',
      '    testImplementation(platform("org.junit:junit-bom:$junit"))',
      "}",
      "fun greet(name: String) = println(name)",
    ].join("\n"),
  );
  for (const expected of [
    "plugins:function",
    "val:keyword",
    "String:type",
    '"5.11":string',
    "implementation:function",
    "// g:comment",
    "platform:function",
    "${:keyword",
    "$:keyword",
    "fun:keyword",
    "greet:function",
  ]) {
    assert.ok(out.includes(expected), `${expected} in ${out.join(" | ")}`);
  }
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

test("typescript", () => {
  const out = styled(
    "source.ts",
    [
      "/** Docs @param a */",
      'import type { A } from "./a.ts";',
      "@Service()",
      "export abstract class Shop<T> extends Base implements Open {",
      "  private readonly names: Map<string, number> = new Map();",
      "  type = 1;",
      "  async find(id: string): Promise<void> { return this.load(MAX_SIZE, 0x1F, 1.5e3); }",
      "}",
      "const add = (a: number) => a / 2 / 3;",
      "type Id = string | undefined;",
      "const found = /a[/]\\/b/gi.test(x);",
      "const text = `a ${format({ b: 1 })} c`; // done",
      "const object = { if: 1, new: 2 };",
    ].join("\n"),
  );
  for (const expected of [
    "/** Docs :comment",
    "import:keyword",
    "from:keyword",
    '"./a.ts":string',
    "Service:annotation",
    "abstract:modifier",
    "class:keyword",
    "Shop:type",
    "extends:modifier",
    "readonly:modifier",
    "string:keyword",
    "Promise:type",
    "find:function",
    "load:function",
    "0x1F:number",
    "add:function",
    "Id:type",
    "format:function",
    " c`:string",
    "// done:comment",
  ]) {
    assert.ok(out.includes(expected), `${expected} in ${out.join(" | ")}`);
  }
  assert.ok(out.some((piece) => piece.startsWith("/a[/]")), "a regular expression is one piece");
  assert.ok(!out.some((piece) => piece.includes("/ 2 /")), "a division is none");
  assert.equal(out.filter((piece) => piece === "new:keyword").length, 1, "a key of an object is no keyword");
});

test("jsx in javascript and typescript", () => {
  for (const scope of ["source.js", "source.tsx"]) {
    const out = styled(
      scope,
      [
        "const View = () => (",
        '  <Panel title="Hi" wide onClick={() => go(1)}>',
        "    if this is text <b>bold</b> {count > 1 ? <i /> : null}",
        "  </Panel>",
        ");",
        "const after = a < b;",
        "return 1;",
      ].join("\n"),
    );
    for (const expected of ["const:keyword", "View:function", "go:function", "1:number", "null:constant", "return:keyword", '"Hi":string']) {
      assert.ok(out.includes(expected), `${scope}: ${expected} in ${out.join(" | ")}`);
    }
    assert.ok(!out.includes("if:keyword"), `${scope}: text in a tag is not code`);
    for (const tag of ["Panel", "b", "i"]) {
      assert.ok(out.some((piece) => piece.startsWith(`${tag}:`) && !piece.endsWith(":variable")), `${scope}: ${tag} in ${out.join(" | ")}`);
    }
  }
});

test("markdown", () => {
  const out = styled(
    "text.html.markdown",
    ["# Title", "- a **bold** word, `code` and [a link](docs/a.md)", "```java", "# not a title", "```", "> quoted", "<!-- hidden -->"].join("\n"),
  );
  for (const expected of ["# Title:keyword", "-:keyword", "**bold**:keyword", "`code`:string", "a link:function", "docs/a.md:string", "# not a title:string", ">:keyword", "<!-- hidden -->:comment"]) {
    assert.ok(out.includes(expected), `${expected} in ${JSON.stringify(out)}`);
  }
});

const has = (out: string[], expected: string[]) => {
  for (const one of expected) assert.ok(out.includes(one), `${one} in ${out.join(" | ")}`);
};

test("css", () => {
  const out = styled("source.css", '/* a */\n@media screen and (min-width: 10px) {\n  a.link:hover, #top > li[data-x="1"]::before {\n    color: #ff0000; margin: -1.5em auto !important;\n    background: url(a.png) var(--gap);\n    --gap: calc(1px + 2%)\n  }\n}\np { color: red }');
  has(out, ["/* a */:comment", "@media:keyword", "and:keyword", "10px:number", "a:keyword", ".link:property", ":hover:property", "#top:property", "li:keyword", "::before:property", "color:property", "#ff0000:constant", "-1.5em:number", "!important:keyword", "url:function", "a.png:string", "--gap:property", "calc:function", "p:keyword"]);
  assert.ok(!out.includes("red:keyword") && !out.includes("auto:keyword"), "values are no tags");
});

test("scss and less", () => {
  has(styled("source.scss", '$gap: 4px; // note\n@mixin box($a) { padding: $a; }\n.card {\n  &:hover { color: red; }\n  .in-#{$name} { @include box($gap); }\n  a:focus { top: 0 }\n}'), ["$gap:parameter", "4px:number", "// note:comment", "@mixin:keyword", "$a:parameter", "padding:property", ".card:property", ":hover:property", "color:property", "$name:parameter", "@include:keyword", "box:function", "a:keyword", ":focus:property", "top:property"]);
  has(styled("source.less", "@gap: 4px;\n.a { .round(@gap); width: ~\"@{gap}\"; @media print { top: @gap } }"), ["@gap:parameter", "4px:number", ".round:function", "width:property", "@media:keyword", "top:property"]);
});

test("html with code in it", () => {
  const out = styled("text.html", '<!DOCTYPE html>\n<div class="a">x &amp; y</div>\n<script>\n  const a = `open\n</script>\n<style media="print">\np { top: 0 }\n</style>\n<script src="a.js"></script><b id=c>t</b>');
  has(out, ["div:keyword", "class:property", '"a":string', "&amp;:constant", "script:keyword", "const:keyword", "style:keyword", "top:property", "src:property", "b:keyword", "id:property"]);
});

test("vue", () => {
  const out = styled("source.vue", '<script setup lang="ts">\nconst a: number = 1\n</script>\n<template>\n  <Shop v-if="a > 1" :name="b ? \'x\' : 2" @click.stop="go()" #head plain="yes">{{ a + 3 }}</Shop>\n</template>\n<style lang="scss" scoped>\n$x: 1px;\n</style>');
  has(out, ["script:keyword", "setup:property", "const:keyword", "number:keyword", "template:keyword", "Shop:keyword", "v-if:keyword", ":name:keyword", "'x':string", "2:number", "@click.stop:keyword", "go:function", "#head:keyword", '"yes":string', "{{:keyword", "3:number", "style:keyword", "scoped:property", "$x:parameter"]);
});

test("python", () => {
  const out = styled(
    "source.python",
    [
      '"""Docs',
      'end"""',
      "from shop import Order  # why",
      "@app.route",
      "class Cart(Base):",
      "    async def total(self, n: int = 0x1F) -> float:",
      "        if n is None: return 1_0.5e3",
      '        print(f"sum {sum(n)}\\n", rb"\\n", MAX_SIZE)',
      "        match = 1",
      "        match n:",
      "            case Order(): pass",
    ].join("\n"),
  );
  for (const expected of [
    '"""Docs:string',
    'end""":string',
    "from:keyword",
    "Order:type",
    "# why:comment",
    "app.route:annotation",
    "class:keyword",
    "Cart:type",
    "async:modifier",
    "def:keyword",
    "total:function",
    "0x1F:number",
    "1_0.5e3:number",
    "print:function",
    "sum:function",
    "MAX_SIZE:constant",
    "match:keyword",
    "case:keyword",
  ])
    assert.ok(out.includes(expected), `${expected} in ${out.join(" ")}`);
  assert.equal(out.filter((piece) => piece === "match:keyword").length, 1);
});

test("go", () => {
  const out = styled(
    "source.go",
    [
      "package main",
      "//go:build linux",
      "import `fmt`",
      "type Shop struct { size int64 }",
      "func (s *Shop) Total(n int) (float64, error) {",
      "\tdefer close(s)",
      "\tfor i := range 0x1F { fmt.Printf(\"%d\\n\", 'x') } /* a",
      "b */",
      "\treturn 1.5e3, nil",
      "}",
    ].join("\n"),
  );
  for (const expected of ["package:keyword", "go:build:keyword", "`fmt`:string", "Shop:type", "struct:keyword", "func:keyword", "Total:function", "defer:keyword", "Printf:function", "0x1F:number", "'x':string", "b */:comment", "1.5e3:number"])
    assert.ok(out.includes(expected), `${expected} in ${out.join(" ")}`);
  const mod = styled("source.go.mod", "module a.b/c\n\nrequire (\n\tx.y/v2 v2.1.0 // indirect\n)");
  assert.deepEqual(mod, ["module:keyword", "require:keyword", "v2.1.0:number", "// indirect:comment"]);
});

/** Each of `expected` is among the styled pieces of `text`. */
function styles(scope: string, text: string[], expected: string[]): void {
  const out = styled(scope, text.join("\n"));
  for (const one of expected) assert.ok(out.includes(one), `${one} in ${out.join(" ")}`);
}

test("rust", () => {
  styles(
    "source.rust",
    [
      "/// Docs",
      "/* a /* b */ c */ use std::io;",
      "#[derive(Debug)]",
      "pub struct Shop<'a> { name: &'a str }",
      "impl Shop<'_> {",
      "    pub fn total(&self) -> u32 { if ok { println!(\"{x} \\n\") } else { 1_000u32 } }",
      "}",
      "const LIMIT: char = 'x';",
      'let raw = r#"a " b"#; let after = 0xFF;',
    ],
    ["/// Docs:comment", "use:keyword", "derive:annotation", "pub:modifier", "struct:keyword", "Shop:type", "total:function", "u32:keyword", "if:keyword", "println!:function", "1_000u32:number", "'x':string", "0xFF:number"],
  );
  assert.ok(!styled("source.rust", "/* a /* b */ let */ let x").includes("let:comment"));
});

test("c and c++", () => {
  styles(
    "source.cpp",
    [
      "#include <vector>",
      "#define LIMIT 10",
      "namespace shop {",
      "template <typename T> class Cart final : public Base {",
      "  [[nodiscard]] int total() const { return 1'000 + 0x1Fu; }",
      '  const char* raw = R"x(a )" b)x"; auto c = \'\\n\';',
      "};",
      "}  // end",
    ],
    ["#:keyword", "include:keyword", "<vector>:string", "namespace:keyword", "class:keyword", "Cart:type", "nodiscard:annotation", "int:keyword", "total:function", "return:keyword", "1'000:number", "0x1Fu:number", "auto:keyword", "// end:comment"],
  );
  styles("source.c", ["#ifdef A", "static int main(void) { struct a b; return sizeof(b); }"], ["static:modifier", "main:function", "struct:keyword", "return:keyword"]);
});

test("cmake", () => {
  styles(
    "source.cmake",
    ["# Build", "if(NOT WIN32)", 'add_executable(app "${NAME}.cpp") # x', "endif()", "#[[ a", "b ]] set(A ON)"],
    ["# Build:comment", "if:keyword", "add_executable:function", "# x:comment", "endif:keyword", "set:function"],
  );
});
