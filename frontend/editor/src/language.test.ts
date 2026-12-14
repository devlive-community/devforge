import assert from "node:assert/strict";
import { test } from "node:test";

import { ChangeSet, EditorSelection, EditorState, type TransactionSpec } from "@codemirror/state";
import type { EditorView } from "@codemirror/view";

import {
  completionResult,
  completionType,
  language,
  type LanguageInfo,
  type LanguageProvider,
  settled,
  showDocumentation,
  shownDocumentation,
  type CompletionItem,
} from "./language.ts";
import { DocumentSync, type ChangedParams, type DocumentInfo } from "./sync.ts";

function item(label: string, from: number, to: number, extra: Partial<CompletionItem> = {}): CompletionItem {
  return { label, from, to, insert: label, sort: label, filter: label, deprecated: false, ...extra };
}

test("a completion list replaces the word its items share and keeps the server's order", () => {
  const result = completionResult(
    { version: 3, incomplete: false, items: [item("println", 4, 6, { kind: "method", detail: "void" }), item("print", 4, 6)] },
    6,
  );
  assert.ok(result);
  assert.equal(result.from, 4);
  assert.equal(result.to, 6);
  assert.ok(result.validFor, "a complete list filters as the word grows");
  const [first, second] = result.options;
  assert.equal(first?.label, "println");
  assert.equal(first?.type, "method");
  assert.equal(first?.detail, "void");
  assert.equal(first?.apply, "println");
  assert.ok((first?.boost ?? 0) > (second?.boost ?? 0));
  assert.equal(second?.type, undefined);
});

test("items with edits of their own apply them; an incomplete list is asked again", () => {
  const result = completionResult(
    {
      version: 1,
      incomplete: true,
      items: [item("List", 10, 12, { additionalEdits: [{ from: 0, to: 0, insert: "import java.util.List;\n" }] })],
    },
    12,
  );
  assert.ok(result);
  assert.equal(result.validFor, undefined);
  assert.equal(typeof result.options[0]?.apply, "function");
  assert.equal(completionResult({ version: 1, incomplete: false, items: [] }, 0), null);
});

test("kinds map to the list's icons", () => {
  assert.equal(completionType("constructor"), "method");
  assert.equal(completionType("struct"), "class");
  assert.equal(completionType("enumMember"), "constant");
  assert.equal(completionType("snippet"), "text");
  assert.equal(completionType(undefined), undefined);
});

function sync(edit: () => Promise<{ version: number }>): DocumentSync {
  return new DocumentSync({
    me: "me",
    version: 1,
    channel: { edit, get: () => Promise.resolve({ version: 1, text: "" } as DocumentInfo) },
    view: { apply: () => {}, reset: () => {}, length: () => 0 },
  });
}

test("a question waits for typing to reach the core", async () => {
  let confirm: (value: { version: number }) => void = () => {};
  const document = sync(() => new Promise((resolve) => (confirm = resolve)));
  assert.equal(await settled(document), 1);
  document.local(ChangeSet.of([{ from: 0, insert: "a" }], 0), null);
  const asked = settled(document);
  confirm({ version: 2 });
  assert.equal(await asked, 2);

  const stuck = sync(() => new Promise(() => {}));
  stuck.local(ChangeSet.of([{ from: 0, insert: "a" }], 0), null);
  assert.equal(await settled(stuck, 20), null);
  stuck.remote({ id: 1, version: 2, changes: [], origin: "user", source: "me", dirty: true } as ChangedParams);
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

test("quick documentation shows the hover at the cursor until the cursor moves", async () => {
  const none: string[] = [];
  let markdown: string | null = "**List** of items";
  const provider: LanguageProvider = {
    info: () => ({ hover: true }) as LanguageInfo,
    completion: () => Promise.reject(new Error("unused")),
    hover: (version, offset) => {
      assert.deepEqual([version, offset], [1, 6]);
      return Promise.resolve(markdown === null ? null : { markdown, from: 4, to: 8 });
    },
    definition: () => Promise.resolve([]),
    implementation: () => Promise.resolve([]),
    typeDefinition: () => Promise.resolve([]),
    open: () => {},
    none: (kind) => none.push(kind),
  };
  const document = sync(() => Promise.resolve({ version: 1 }));
  const view = headless(
    EditorState.create({
      doc: "new List<>()",
      selection: EditorSelection.cursor(6),
      extensions: language(provider, document, () => {}),
    }),
  );

  assert.equal(await showDocumentation(view, provider, document, 6), true);
  const shown = shownDocumentation(view.state);
  assert.deepEqual([shown?.pos, shown?.end], [4, 8]);
  view.dispatch({ selection: { anchor: 7 } });
  assert.equal(shownDocumentation(view.state), null, "moving the cursor hides it");

  view.dispatch({ selection: { anchor: 6 } });
  markdown = null;
  assert.equal(await showDocumentation(view, provider, document, 6), false);
  assert.equal(shownDocumentation(view.state), null);
  assert.deepEqual(none, ["documentation"], "nothing found is said");
});
