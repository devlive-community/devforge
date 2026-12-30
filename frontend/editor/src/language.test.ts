import assert from "node:assert/strict";
import { test } from "node:test";

import { ChangeSet, EditorSelection, EditorState, type TransactionSpec } from "@codemirror/state";
import type { EditorView } from "@codemirror/view";

import {
  completionResult,
  completionType,
  goToPlace,
  language,
  showHierarchyAt,
  type HierarchyItem,
  type LanguageInfo,
  type LanguageProvider,
  settled,
  showDocumentation,
  shownDocumentation,
  type CompletionItem,
  type Target,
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
  assert.equal(completionType("constructor"), "constructor");
  assert.equal(completionType("struct"), "struct");
  assert.equal(completionType("enumMember"), "enumMember");
  assert.equal(completionType("nonsense"), "text");
  assert.equal(completionType("folder"), "folder");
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
    references: () => Promise.resolve([]),
    hierarchy: () => Promise.resolve([]),
    hierarchyChildren: () => Promise.resolve([]),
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

test("a snippet item fills in its template and selects its first field", () => {
  // `item.var` at the end of the line: the item replaces `item.var` from 0.
  const result = completionResult(
    {
      version: 1,
      incomplete: false,
      items: [item("var", 0, 8, { insert: "Item ${1:item} = item;${0}", snippet: true })],
    },
    8,
  );
  const option = result?.options[0];
  assert.equal(typeof option?.apply, "function");
  const view = headless(EditorState.create({ doc: "item.var", selection: EditorSelection.cursor(8) }));
  (option?.apply as (view: EditorView, completion: unknown, from: number, to: number) => void)(view, option, result?.from ?? 0, 8);
  assert.equal(view.state.doc.toString(), "Item item = item;");
  const selected = view.state.selection.main;
  assert.deepEqual([selected.from, selected.to], [5, 9], "the name is selected to type over");
});

test("the list's range is the one most items replace", () => {
  // `list.va`: members replace `va`, a postfix template the whole `list.va`.
  const result = completionResult(
    {
      version: 1,
      incomplete: false,
      items: [item("value", 5, 7), item("valid", 5, 7), item("var", 0, 7, { insert: "var x = list;", snippet: true })],
    },
    7,
  );
  assert.equal(result?.from, 5);
});

test("usages are listed even when there is one; a jump to one place goes there", async () => {
  const place = { path: "/a/A.java", range: { start: { line: 0, character: 0 }, end: { line: 0, character: 1 } } } as unknown as Target;
  const chosen: string[] = [];
  const opened: string[] = [];
  const provider: LanguageProvider = {
    info: () => ({ definition: true, references: true }) as LanguageInfo,
    completion: () => Promise.reject(new Error("unused")),
    hover: () => Promise.resolve(null),
    definition: () => Promise.resolve([place]),
    implementation: () => Promise.resolve([]),
    typeDefinition: () => Promise.resolve([]),
    references: () => Promise.resolve([place]),
    hierarchy: () => Promise.resolve([]),
    hierarchyChildren: () => Promise.resolve([]),
    open: (_target, name) => opened.push(`open ${name}`),
    choose: (_targets, kind) => chosen.push(kind),
  };
  const document = sync(() => Promise.resolve({ version: 1 }));
  const view = headless(EditorState.create({ doc: "Files.createDirectories(p)" }));
  assert.equal(await goToPlace("references", view, provider, document, 0), true);
  // The name jumped from goes along, for a place that does not point at it.
  assert.equal(await goToPlace("definition", view, provider, document, 8), true);
  assert.deepEqual([chosen, opened], [["references"], ["open createDirectories"]]);
});

test("a hierarchy is shown when the provider has its top, and said when not", async () => {
  const top: HierarchyItem = { name: "List", kind: "interface", provider: "p", data: 1 };
  let items: HierarchyItem[] = [top];
  const shown: unknown[] = [];
  const none: string[] = [];
  const provider: LanguageProvider = {
    info: () => ({ typeHierarchy: true, callHierarchy: false }) as LanguageInfo,
    completion: () => Promise.reject(new Error("unused")),
    hover: () => Promise.resolve(null),
    definition: () => Promise.resolve([]),
    implementation: () => Promise.resolve([]),
    typeDefinition: () => Promise.resolve([]),
    references: () => Promise.resolve([]),
    hierarchy: (_version, offset, kind) => {
      assert.deepEqual([offset, kind], [0, "type"]);
      return Promise.resolve(items);
    },
    hierarchyChildren: () => Promise.resolve([]),
    open: () => {},
    showHierarchy: (kind, found) => shown.push([kind, found.length]),
    none: (kind) => none.push(kind),
  };
  const document = sync(() => Promise.resolve({ version: 1 }));
  const view = headless(EditorState.create({ doc: "List" }));
  assert.equal(await showHierarchyAt("type", view, provider, document, 0), true);
  items = [];
  assert.equal(await showHierarchyAt("type", view, provider, document, 0), false);
  assert.equal(await showHierarchyAt("call", view, provider, document, 0), false);
  assert.deepEqual(shown, [["type", 1]]);
  assert.deepEqual(none, ["typeHierarchy", "callHierarchy"]);
});

test("a method comes with its parentheses, the cursor between them", () => {
  const result = completionResult(
    { version: 1, incomplete: false, items: [item("println", 4, 7, { insert: "println();", select: [8, 8] })] },
    7,
  );
  const option = result?.options[0];
  // One more letter was typed since.
  const view = headless(EditorState.create({ doc: "out.prin", selection: EditorSelection.cursor(8) }));
  (option?.apply as (view: EditorView, completion: unknown, from: number, to: number) => void)(view, option, 4, 8);
  assert.equal(view.state.doc.toString(), "out.println();");
  assert.equal(view.state.selection.main.head, 12);
  // The semicolon there already is the statement's.
  const ended = headless(EditorState.create({ doc: "out.pri;", selection: EditorSelection.cursor(7) }));
  (option?.apply as (view: EditorView, completion: unknown, from: number, to: number) => void)(ended, option, 4, 7);
  assert.equal(ended.state.doc.toString(), "out.println();");
});
