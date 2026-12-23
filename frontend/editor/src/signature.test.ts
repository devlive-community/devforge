import assert from "node:assert/strict";
import { test } from "node:test";

import { EditorState, type TransactionSpec } from "@codemirror/state";
import type { EditorView } from "@codemirror/view";

import { outdated } from "./outdated.ts";
import {
  type SignatureHelpAnswer,
  type SignatureSource,
  showSignatures,
  shownSignatures,
  signatureHelp,
  signatureParts,
  unfit,
} from "./signature.ts";

const two = { label: "sub(int from, int to)", parameters: [[4, 12], [14, 20]] as [number, number][] };

test("the parameter the argument goes to is marked in its signature", () => {
  assert.deepEqual(signatureParts({ ...two, activeParameter: 1 }), [
    { text: "sub(", active: false },
    { text: "int from", active: false },
    { text: ", ", active: false },
    { text: "int to", active: true },
    { text: ")", active: false },
  ]);
  // Past the last parameter: none, and the signature does not fit.
  assert.equal(signatureParts({ ...two, activeParameter: 2 }).some((p) => p.active), false);
  assert.equal(unfit({ ...two, activeParameter: 2 }), true);
  // A varargs parameter takes every argument after it.
  const varargs = { label: "of(String... names)", parameters: [[3, 18]] as [number, number][], activeParameter: 3 };
  assert.equal(signatureParts(varargs)[1]?.active, true);
  assert.equal(unfit(varargs), false);
  assert.equal(unfit({ label: "run()", parameters: [], activeParameter: 0 }), false);
});

/** A view over a state, enough for what does not draw. */
function headless(state: EditorState): EditorView {
  const view = {
    state,
    dispatch(spec: TransactionSpec) {
      view.state = view.state.update(spec).state;
    },
  };
  return view as unknown as EditorView;
}

test("asked for, the signatures at the cursor show, and none says so", async () => {
  let answer: SignatureHelpAnswer | null = { signatures: [{ ...two, activeParameter: 0 }], active: 0 };
  const asked: [number, number, string | null][] = [];
  let nothing = 0;
  const source: SignatureSource = {
    triggers: () => ["("],
    enabled: () => true,
    ask: (version, offset, trigger) => {
      asked.push([version, offset, trigger]);
      return Promise.resolve(answer);
    },
    settled: () => Promise.resolve(4),
    none: () => {
      nothing += 1;
    },
  };
  const view = headless(
    EditorState.create({ doc: "sub(1, 2)", selection: { anchor: 4 }, extensions: signatureHelp(source, () => {}) }),
  );
  assert.equal(await showSignatures(view, source), true);
  assert.deepEqual(asked, [[4, 4, null]]);
  assert.equal(shownSignatures(view.state)?.signatures[0]?.label, "sub(int from, int to)");

  answer = null;
  assert.equal(await showSignatures(view, source), false);
  assert.equal(shownSignatures(view.state), null, "hidden once the call is left");
  assert.equal(nothing, 1);
});

test("a language without parameter info says so when asked", async () => {
  let nothing = 0;
  const source: SignatureSource = {
    triggers: () => [],
    enabled: () => false,
    ask: () => Promise.reject(new Error("not asked")),
    settled: () => Promise.resolve(1),
    none: () => {
      nothing += 1;
    },
  };
  const view = headless(EditorState.create({ doc: "f()", extensions: signatureHelp(source, () => {}) }));
  assert.equal(await showSignatures(view, source), false);
  assert.equal(nothing, 1);
});

test("an answer that comes too late is no error, and what the user asked for says so", async () => {
  const late = { error: { code: "language.outdated" } };
  const heard: unknown[] = [];
  const source: SignatureSource = {
    triggers: () => ["("],
    enabled: () => true,
    ask: () => Promise.reject(late),
    settled: () => Promise.resolve(1),
  };
  assert.equal(outdated(late), true);
  assert.equal(outdated({ error: { code: "lsp.timeout" } }), false);
  assert.equal(outdated(new Error("x")), false);
  const view = headless(EditorState.create({ doc: "f()", extensions: signatureHelp(source, (reason) => heard.push(reason)) }));
  await assert.rejects(showSignatures(view, source), (reason) => reason === late);
  assert.deepEqual(heard, []);
});
