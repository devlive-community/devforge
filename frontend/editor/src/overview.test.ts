import assert from "node:assert/strict";
import { test } from "node:test";

import { setDiagnostics } from "@codemirror/lint";
import { SearchQuery, openSearchPanel, search, setSearchQuery } from "@codemirror/search";
import { EditorState, type TransactionSpec } from "@codemirror/state";
import type { EditorView } from "@codemirror/view";

import { changeMarkers, setChangeBase } from "./changeMarkers.ts";
import { barAt, barsOf, searchHits, stateMarks, type OverviewMark } from "./overview.ts";

test("bars of a kind that touch are one, and worse kinds are drawn last", () => {
  const mark = (kind: OverviewMark["kind"], from: number, to = from): OverviewMark => ({ kind, from, to });
  const place = ({ from, to }: OverviewMark): [number, number] => [from / 1000, to / 1000];
  const bars = barsOf([mark("error", 500), mark("search", 510), mark("search", 500), mark("added", 0, 200), mark("warning", 999)], 100, place);
  assert.deepEqual(bars, [
    { kind: "added", top: 0, bottom: 20, at: 0 },
    { kind: "search", top: 50, bottom: 54, at: 500 },
    { kind: "warning", top: 97, bottom: 100, at: 999 },
    { kind: "error", top: 50, bottom: 53, at: 500 },
  ]);
  assert.equal(barAt(bars, 51)?.kind, "error", "the one on top");
  assert.equal(barAt(bars, 57)?.kind, "search", "the nearest");
  assert.equal(barAt(bars, 70), undefined);
  const many = Array.from({ length: 1000 }, (_, at) => mark("search", at));
  assert.equal(barsOf(many, 100, place).length, 1);
});

test("problems and changes are marked, hints are not", () => {
  const start = EditorState.create({ doc: "one\ntwo\nthree\n", extensions: [changeMarkers()] });
  const compared = start.update({ effects: setChangeBase.of({ base: "one\n2\nthree\nfour\n", handlers: { open() {} } }) }).state;
  const state = compared.update(
    setDiagnostics(compared, [
      { from: 0, to: 3, message: "a", severity: "error" },
      { from: 4, to: 7, message: "b", severity: "hint" },
    ]),
  ).state;
  assert.deepEqual(stateMarks(state), [
    { kind: "modified", from: 4, to: 7 },
    { kind: "deleted", from: 14, to: 14 },
    { kind: "error", from: 0, to: 3 },
  ]);
});

test("what the search finds is marked while its panel is open", () => {
  let state = EditorState.create({ doc: "ab ab\nab", extensions: [search({ createPanel: () => ({ dom: {} as HTMLElement }) })] });
  const dispatch = (spec: TransactionSpec) => (state = state.update(spec).state);
  dispatch({ effects: setSearchQuery.of(new SearchQuery({ search: "ab" })) });
  assert.deepEqual(searchHits(state), []);
  openSearchPanel({
    get state() {
      return state;
    },
    dispatch,
  } as unknown as EditorView);
  dispatch({ effects: setSearchQuery.of(new SearchQuery({ search: "ab" })) });
  assert.deepEqual(searchHits(state).map((hit) => hit.from), [0, 3, 6]);
  dispatch({ effects: setSearchQuery.of(new SearchQuery({ search: "(", regexp: true })) });
  assert.deepEqual(searchHits(state), []);
});
