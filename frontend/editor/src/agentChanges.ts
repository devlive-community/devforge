// What the AI agent changed in the text and the user has not looked at yet: the text is
// compared with the one it had before (its base). Each change has its new lines colored, its
// old ones shown above, and buttons to accept it or put it back; a bar at the top goes from one
// to the next and takes them all. What the user types elsewhere goes into the base, so it is
// never shown as the agent's.

import { Annotation, type EditorState, type Extension, type Range, StateEffect, StateField, type Text } from "@codemirror/state";
import { Decoration, type DecorationSet, EditorView, type Panel, WidgetType, showPanel } from "@codemirror/view";

import { gotoAmong } from "./changeMarkers.ts";
import { baseLines, lineChanges, rollback, staged, type LineChange } from "./lineChanges.ts";
import { splitLines } from "./merge3.ts";

/** Why the core changed the text (`user`, `plugin`, `undo`, `redo`, `reload`), on its changes. */
export const coreOrigin = Annotation.define<string>();

/** The words of the marks. */
export interface AgentChangeTexts {
  /** What the bar at the top says of `count` changes. */
  title(count: number): string;
  change: string;
  accept: string;
  reject: string;
  acceptAll: string;
  rejectAll: string;
  previous: string;
  next: string;
}

export interface AgentChangeHandlers {
  texts: AgentChangeTexts;
  /** The text is compared with `base` from now on; `rejected` when the user put a change back. */
  changed(base: string, rejected: boolean): void;
  /** Puts the whole file back as it was. */
  rejectAll(): void;
}

interface Shown {
  base: string;
  handlers: AgentChangeHandlers;
  changes: LineChange[];
  decorations: DecorationSet;
  /** Texts there were with the base each had, for undo and redo to come back to. */
  before: readonly { text: Text; base: string }[];
}

/** How many texts undo and redo find their base for. */
const KEPT = 100;

/** Marks what differs from `base` from now on; `null` stops. */
export const setAgentBase = StateEffect.define<{ base: string; handlers: AgentChangeHandlers } | null>();
/** Compares with another base because the user accepted something. */
const accepted = StateEffect.define<string>();
const REJECT = "input.rejectAgentChange";

/** One replacement of the text, in its positions. */
export interface Typed {
  from: number;
  to: number;
  insert: string;
}

/** `base` with those of `edits` (made to `doc`) that touch none of the `changes` since it. */
export function absorbed(base: string, doc: Text, changes: readonly LineChange[], edits: readonly Typed[]): string {
  const lines = splitLines(base);
  const starts = [0];
  for (const line of lines) starts.push(starts[starts.length - 1]! + line.length);
  const eol = base.includes("\r\n") ? "\r\n" : "\n";
  /** Where column `column` of unchanged line `line` (from 0) is in the base. */
  const place = (line: number, column: number) => {
    let at = line;
    for (const change of changes) {
      if (change.to <= line) at += change.baseTo - change.baseFrom - (change.to - change.from);
    }
    const length = (lines[at] ?? "").replace(/\r?\n$/, "").length;
    return (starts[at] ?? base.length) + Math.min(column, length);
  };
  let out = base;
  for (const edit of [...edits].sort((a, b) => b.from - a.from)) {
    const first = doc.lineAt(edit.from);
    const last = doc.lineAt(edit.to);
    const touches = changes.some((change) =>
      change.from === change.to
        ? first.number - 1 < change.from && last.number - 1 >= change.from
        : change.from <= last.number - 1 && change.to > first.number - 1,
    );
    if (touches) continue;
    const from = place(first.number - 1, edit.from - first.from);
    const to = place(last.number - 1, edit.to - last.from);
    out = out.slice(0, from) + edit.insert.replace(/\r?\n/g, eol) + out.slice(to);
  }
  return out;
}

/** Where the buttons of `change` stand: before its lines, or after the text's end. */
function placeOf(doc: Text, change: LineChange): { pos: number; side: number } {
  return change.from < doc.lines ? { pos: doc.line(change.from + 1).from, side: -1 } : { pos: doc.length, side: 1 };
}

function button(text: string, run: () => void): HTMLButtonElement {
  const element = document.createElement("button");
  element.type = "button";
  element.textContent = text;
  element.addEventListener("mousedown", (event) => event.preventDefault());
  element.addEventListener("click", run);
  return element;
}

class Block extends WidgetType {
  readonly removed: string;
  readonly texts: AgentChangeTexts;

  constructor(removed: string, texts: AgentChangeTexts) {
    super();
    this.removed = removed;
    this.texts = texts;
  }

  override eq(other: WidgetType): boolean {
    return other instanceof Block && other.removed === this.removed && other.texts === this.texts;
  }

  override toDOM(view: EditorView): HTMLElement {
    const block = document.createElement("div");
    block.className = "cm-df-agent-block";
    block.setAttribute("role", "group");
    block.setAttribute("aria-label", this.texts.change);
    const bar = document.createElement("div");
    bar.className = "cm-df-agent-bar";
    // The change as it is now: the text around it may differ from when this was drawn.
    const run = (what: (view: EditorView, change: LineChange) => void) => () => {
      const at = view.posAtDOM(block);
      const { doc } = view.state;
      const change = view.state.field(shownField)?.changes.find((c) => placeOf(doc, c).pos === at);
      if (change) what(view, change);
      view.focus();
    };
    bar.append(button(this.texts.accept, run(acceptChange)), button(this.texts.reject, run(rejectChange)));
    block.append(bar);
    if (this.removed) {
      const old = document.createElement("pre");
      old.className = "cm-df-agent-removed";
      old.textContent = this.removed;
      block.append(old);
    }
    return block;
  }

  override ignoreEvent(): boolean {
    return true;
  }
}

function acceptChange(view: EditorView, change: LineChange): void {
  const shown = view.state.field(shownField);
  if (shown) view.dispatch({ effects: accepted.of(staged(shown.base, view.state.doc.toString(), change)) });
}

function rejectChange(view: EditorView, change: LineChange): void {
  const shown = view.state.field(shownField);
  if (!shown) return;
  // The last one: the file is as it was, or gone if the agent made it.
  if (shown.changes.length === 1) shown.handlers.rejectAll();
  else view.dispatch({ changes: rollback(shown.base, view.state.doc.toString(), change), userEvent: REJECT });
}

const ADDED = Decoration.line({ class: "cm-df-agent-added" });

function shownFor(state: EditorState, base: string, handlers: AgentChangeHandlers, before: Shown["before"]): Shown {
  const { doc } = state;
  const changes = lineChanges(base, doc.toString());
  const ranges: Range<Decoration>[] = [];
  for (const change of changes) {
    const { pos, side } = placeOf(doc, change);
    const widget = new Block(baseLines(base, change).join("\n"), handlers.texts);
    ranges.push(Decoration.widget({ widget, block: true, side }).range(pos));
    for (let line = change.from + 1; line <= Math.min(change.to, doc.lines); line++) ranges.push(ADDED.range(doc.line(line).from));
  }
  return { base, handlers, changes, decorations: Decoration.set(ranges, true), before };
}

const shownField: StateField<Shown | null> = StateField.define<Shown | null>({
  create: () => null,
  update(value, transaction) {
    const { state, startState } = transaction;
    let next = value;
    if (value && transaction.docChanged) {
      const origin = transaction.annotation(coreOrigin);
      const before = [...value.before, { text: startState.doc, base: value.base }].slice(-KEPT);
      const typed = () => {
        const edits: Typed[] = [];
        transaction.changes.iterChanges((from, to, _fromB, _toB, inserted) => edits.push({ from, to, insert: inserted.toString() }));
        return absorbed(value.base, startState.doc, value.changes, edits);
      };
      let base = value.base;
      if (origin === "undo" || origin === "redo") base = [...before].reverse().find((kept) => kept.text.eq(state.doc))?.base ?? typed();
      else if (origin !== "plugin" && origin !== "reload" && !transaction.isUserEvent(REJECT)) base = typed();
      next = shownFor(state, base, value.handlers, before);
    }
    for (const effect of transaction.effects) {
      if (effect.is(setAgentBase)) next = effect.value && shownFor(state, effect.value.base, effect.value.handlers, []);
      else if (effect.is(accepted) && next) next = shownFor(state, effect.value, next.handlers, []);
    }
    return next;
  },
  provide: (field) => [
    EditorView.decorations.from(field, (shown) => shown?.decorations ?? Decoration.none),
    showPanel.from(field, (shown) => (shown && shown.changes.length > 0 ? topBar : null)),
  ],
});

/** The bar above the text. */
function topBar(view: EditorView): Panel {
  const dom = document.createElement("div");
  dom.className = "cm-df-agent-top";
  dom.setAttribute("role", "toolbar");
  const title = document.createElement("span");
  const texts = view.state.field(shownField)!.handlers.texts;
  const go = (forward: boolean) => () => {
    gotoAmong(view, view.state.field(shownField)?.changes ?? [], forward);
    view.focus();
  };
  const acceptAll = () => {
    const shown = view.state.field(shownField);
    if (shown) view.dispatch({ effects: accepted.of(view.state.doc.toString()) });
    view.focus();
  };
  dom.append(
    title,
    button(texts.previous, go(false)),
    button(texts.next, go(true)),
    button(texts.acceptAll, acceptAll),
    button(texts.rejectAll, () => view.state.field(shownField)?.handlers.rejectAll()),
  );
  const show = () => {
    const text = texts.title(view.state.field(shownField)?.changes.length ?? 0);
    if (title.textContent === text) return;
    title.textContent = text;
    dom.setAttribute("aria-label", text);
  };
  show();
  return { dom, top: true, update: show };
}

const mix = (color: string) => `color-mix(in srgb, var(${color}) 12%, transparent)`;

const agentTheme = EditorView.theme({
  ".cm-df-agent-added": { backgroundColor: mix("--df-success") },
  ".cm-df-agent-removed": {
    margin: "0",
    padding: "0 6px",
    maxHeight: "240px",
    overflow: "auto",
    fontFamily: "var(--font-mono)",
    color: "var(--df-fg-muted)",
    backgroundColor: mix("--df-danger"),
  },
  ".cm-df-agent-bar, .cm-df-agent-top": { display: "flex", alignItems: "center", gap: "4px", padding: "2px 6px", fontFamily: "var(--font-sans)" },
  ".cm-df-agent-top": { padding: "4px 10px", fontSize: "12px" },
  ".cm-df-agent-top span": { flex: "1", minWidth: "0", color: "var(--df-fg-muted)" },
  ".cm-df-agent-bar button, .cm-df-agent-top button": {
    border: "none",
    borderRadius: "4px",
    padding: "1px 6px",
    background: "none",
    color: "var(--df-primary)",
    fontSize: "11px",
    cursor: "default",
  },
  ".cm-df-agent-bar button:hover, .cm-df-agent-top button:hover": { backgroundColor: "var(--df-hover)" },
});

/** Shows what the agent changed once `setAgentBase` gives the text to compare with. */
export function agentChanges(): Extension {
  return [
    shownField,
    EditorView.updateListener.of((update) => {
      const was = update.startState.field(shownField);
      const now = update.state.field(shownField);
      if (!was || !now || update.transactions.some((t) => t.effects.some((e) => e.is(setAgentBase)))) return;
      const rejected = update.transactions.some((t) => t.isUserEvent(REJECT));
      if (rejected || was.base !== now.base) now.handlers.changed(now.base, rejected);
    }),
    agentTheme,
  ];
}

/** What the text is compared with, or `null`. */
export function agentBase(state: EditorState): string | null {
  return state.field(shownField, false)?.base ?? null;
}

/** The agent's changes in the text. */
export function agentChangesOf(state: EditorState): readonly LineChange[] {
  return state.field(shownField, false)?.changes ?? [];
}
