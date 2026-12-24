import assert from "node:assert/strict";
import { test } from "node:test";

import { EditorState } from "@codemirror/state";

import { headersAt } from "./stickyLines.ts";
import { type OutlineNode, structure, structureField } from "./structure.ts";

const TEXT = `/** A Shop. */
@Named("add")
class Shop {
  /** Does add things. */
  @Path("add")
  int add(int a) {
    return a;
  }
  int one() { return 1; }
}
`;
const at = (text: string) => TEXT.indexOf(text);
const line = (pos: number) => TEXT.slice(pos, TEXT.indexOf("\n", pos)).trim();
const node = (name: string, from: string, to: string, children: OutlineNode[] = []): OutlineNode => ({ name, detail: null, kind: "x", from: at(from), to: at(to) + to.length, children });

const state = EditorState.create({ doc: TEXT, extensions: structure() });
state.field(structureField).outline.push(
  node("Shop", "/** A Shop", "1; }\n}", [node("add", "/** Does", "a;\n  }"), node("one", "int one", "1; }")]),
);

test("the lines with the names are kept, not the comments before them", () => {
  assert.deepEqual(headersAt(state, at("    return a")).map(line), ["class Shop {", "int add(int a) {"]);
});

test("a line still in sight is not kept", () => {
  assert.deepEqual(headersAt(state, at("  int add")).map(line), ["class Shop {"]);
  assert.deepEqual(headersAt(state, at("class Shop")), []);
  assert.deepEqual(headersAt(state, at("  int one")).map(line), ["class Shop {"]);
});
