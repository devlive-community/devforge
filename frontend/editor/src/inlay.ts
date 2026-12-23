// Inlay hints: short labels the language shows in the text without being part of it, such as
// a parameter's name before an argument. They are asked for the visible part of the
// document once typing pauses and after scrolling, and follow the text until the next answer.

import { type EditorState, type Extension, Facet, RangeSetBuilder, StateEffect, StateField } from "@codemirror/state";
import {
  Decoration,
  type DecorationSet,
  EditorView,
  ViewPlugin,
  type ViewUpdate,
  WidgetType,
} from "@codemirror/view";


import { outdated } from "./outdated.ts";

/** One hint, `offset` in UTF-16 of the version it was asked at. */
export interface InlayHint {
  offset: number;
  label: string;
  /** `parameter`, `type` or `other`. */
  kind: string;
  padLeft: boolean;
  padRight: boolean;
}

/** What inlay hints need of the document's language. */
export interface InlaySource {
  enabled(): boolean;
  /** The hints of `from..to` at `version`. */
  ask(version: number, from: number, to: number): Promise<InlayHint[]>;
  settled(): Promise<number | null>;
  /** The version the editor's text is at. */
  version(): number;
}

/** Whether the user shows inlay hints; the last value given wins. */
export const inlayHintsShown = Facet.define<boolean, boolean>({
  combine: (values) => values[values.length - 1] ?? true,
});

/** Asks the hints again: what they depend on changed (the language learned the project). */
export const refreshInlayHints = StateEffect.define<null>();

const setHints = StateEffect.define<DecorationSet>();

const hints = StateField.define<DecorationSet>({
  create: () => Decoration.none,
  update(set, tr) {
    for (const effect of tr.effects) if (effect.is(setHints)) return effect.value;
    return tr.docChanged ? set.map(tr.changes) : set;
  },
  provide: (field) => EditorView.decorations.from(field),
});

class HintWidget extends WidgetType {
  readonly hint: InlayHint;
  constructor(hint: InlayHint) {
    super();
    this.hint = hint;
  }
  override eq(other: HintWidget): boolean {
    const a = this.hint;
    const b = other.hint;
    return a.label === b.label && a.kind === b.kind && a.padLeft === b.padLeft && a.padRight === b.padRight;
  }
  toDOM(): HTMLElement {
    const dom = document.createElement("span");
    dom.className = `cm-df-inlay cm-df-inlay-${this.hint.kind}`;
    if (this.hint.padLeft) dom.classList.add("cm-df-inlay-pad-left");
    if (this.hint.padRight) dom.classList.add("cm-df-inlay-pad-right");
    dom.textContent = this.hint.label;
    return dom;
  }
  override ignoreEvent(): boolean {
    return false;
  }
}

/** The decorations of `found`, which are for the text of `state`. */
export function hintDecorations(state: EditorState, found: InlayHint[]): DecorationSet {
  const length = state.doc.length;
  const sorted = found
    .filter((hint) => hint.offset >= 0 && hint.offset <= length)
    .map((hint) => ({ hint, side: hint.kind === "type" ? 1 : -1 }))
    .sort((a, b) => a.hint.offset - b.hint.offset || a.side - b.side);
  const builder = new RangeSetBuilder<Decoration>();
  for (const { hint, side } of sorted) {
    // A parameter's name goes before the cursor at the argument, a type after the name.
    builder.add(hint.offset, hint.offset, Decoration.widget({ widget: new HintWidget(hint), side }));
  }
  return builder.finish();
}

/** How long typing pauses before the hints are asked again. */
const PAUSE_MS = 400;

/** Inlay hints of the document's language; `onError` hears what failed. */
export function inlayHints(source: InlaySource, onError: (reason: unknown) => void): Extension {
  const asker = ViewPlugin.fromClass(
    class {
      timer: ReturnType<typeof setTimeout> | undefined;
      shown: boolean;
      readonly view: EditorView;
      constructor(view: EditorView) {
        this.view = view;
        this.shown = view.state.facet(inlayHintsShown);
        this.schedule(0);
      }
      update(update: ViewUpdate) {
        const shown = update.state.facet(inlayHintsShown);
        if (shown !== this.shown) {
          this.shown = shown;
          if (!shown) {
            clearTimeout(this.timer);
            this.clear();
            return;
          }
          this.schedule(0);
          return;
        }
        const refreshed = update.transactions.some((tr) => tr.effects.some((e) => e.is(refreshInlayHints)));
        if (refreshed) this.schedule(0);
        else if (update.docChanged) this.schedule(PAUSE_MS);
        else if (update.viewportChanged) this.schedule(PAUSE_MS / 2);
      }
      schedule(delay: number) {
        if (!this.shown) return;
        clearTimeout(this.timer);
        this.timer = setTimeout(
          () =>
            void this.ask().catch((reason: unknown) => {
              // The text moved on: the next answer will be for it.
              if (!outdated(reason)) onError(reason);
            }),
          delay,
        );
      }
      clear() {
        if (this.view.state.field(hints).size > 0) this.view.dispatch({ effects: setHints.of(Decoration.none) });
      }
      async ask() {
        if (!source.enabled()) {
          this.clear();
          return;
        }
        const version = await source.settled();
        if (version === null) return;
        const { from, to } = this.view.viewport;
        const found = await source.ask(version, from, to);
        // The text moved on: the next answer will be for it.
        if (source.version() !== version || !this.shown) return;
        this.view.dispatch({ effects: setHints.of(hintDecorations(this.view.state, found)) });
      }
      destroy() {
        clearTimeout(this.timer);
      }
    },
  );
  return [hints, asker];
}
