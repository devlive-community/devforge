import assert from "node:assert/strict";
import { test } from "node:test";

import { Registry, sameState, type RawGrammar } from "./tokenizer.ts";
import { styleOf } from "./styles.ts";

const demo: RawGrammar = {
  scopeName: "source.demo",
  patterns: [
    { include: "#comments" },
    { match: "\\b(if|else|return)\\b", name: "keyword.control.demo" },
    { match: "\\b(\\d+)\\b", name: "constant.numeric.demo" },
    {
      begin: '"',
      end: '"',
      name: "string.quoted.double.demo",
      patterns: [{ match: "\\\\.", name: "constant.character.escape.demo" }],
    },
    {
      begin: "<<(\\w+)",
      end: "^\\1$",
      name: "string.unquoted.heredoc.demo",
    },
    { match: "(fn)\\s+(\\w+)", captures: { "1": { name: "storage.type.demo" }, "2": { name: "entity.name.function.demo" } } },
    { begin: "```", end: "```", contentName: "meta.embedded.json", patterns: [{ include: "source.json" }] },
  ],
  repository: {
    comments: {
      patterns: [
        { begin: "/\\*", end: "\\*/", name: "comment.block.demo" },
        { match: "//.*$", name: "comment.line.demo" },
      ],
    },
  },
};

const json: RawGrammar = {
  scopeName: "source.json",
  patterns: [{ match: "true|false", name: "constant.language.json" }],
};

function lines(registry: Registry, scope: string, text: string): string[][] {
  let state = registry.initial(scope);
  assert.ok(state);
  const out: string[][] = [];
  for (const line of text.split("\n")) {
    const result = registry.tokenizeLine(line, state);
    out.push(
      result.tokens.map((t) => `${line.slice(t.start, t.end)}:${styleOf(t.scopes) ?? "-"}`),
    );
    state = result.state;
  }
  return out;
}

function registry(): Registry {
  const r = new Registry();
  r.add(demo);
  r.add(json);
  return r;
}

test("matches, captures and repositories", () => {
  assert.deepEqual(lines(registry(), "source.demo", "if x return 42 // done\nfn main"), [
    ["if:keyword", " x :-", "return:keyword", " :-", "42:number", " :-", "// done:comment"],
    ["fn:keyword", " :-", "main:function"],
  ]);
});

test("regions span lines and their patterns apply inside", () => {
  assert.deepEqual(lines(registry(), "source.demo", 'a "x\\ny\nz" /* c\nc */ 1'), [
    ["a :-", '"x:string', "\\n:string", "y:string"],
    ['z":string', " :-", "/* c:comment"],
    ["c */:comment", " :-", "1:number"],
  ]);
});

test("end patterns refer back to the begin match", () => {
  assert.deepEqual(lines(registry(), "source.demo", "<<EOT\nif EOT\nEOT\nif"), [
    ["<<EOT:string"],
    ["if EOT:string"],
    ["EOT:string"],
    ["if:keyword"],
  ]);
});

test("other grammars are included by scope name", () => {
  assert.deepEqual(lines(registry(), "source.demo", "```\ntrue 1\n```"), [
    ["```:-"],
    ["true:constant", " 1:-"],
    ["```:-"],
  ]);
  assert.deepEqual(Registry.dependencies(demo), ["source.json"]);
});

test("states compare by the regions they hold", () => {
  const r = registry();
  const start = r.initial("source.demo");
  assert.ok(start);
  const a = r.tokenizeLine("/* open", start).state;
  const b = r.tokenizeLine("/* other", start).state;
  const closed = r.tokenizeLine("x", start).state;
  assert.ok(sameState(a, b));
  assert.ok(!sameState(a, closed));
  assert.ok(sameState(closed, start));
  assert.equal(r.initial("source.unknown"), null);
});

test("a pattern that cannot match without consuming never stalls a line", () => {
  const r = new Registry();
  r.add({ scopeName: "source.empty", patterns: [{ match: "(?=x)", name: "keyword.x" }, { begin: "(?=y)", end: "(?=y)" }] });
  const state = r.initial("source.empty");
  assert.ok(state);
  const result = r.tokenizeLine("xxyy", state);
  assert.equal(result.tokens.map((t) => t.end).at(-1), 4);
});
