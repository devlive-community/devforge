// Icons in the gutter beside the lines that can be run: a main method, a test, a test class.
// Clicking one asks the page what to do there. One of a test shows how it last ended. They move with their lines as the text is edited.

import { RangeSet, StateEffect, StateField, type Extension, type Range } from "@codemirror/state";
import { EditorView, GutterMarker, gutter } from "@codemirror/view";

/** A line that can be run, as the core gives it (`run/places`). */
export interface RunPlace {
  /** From 0. */
  line: number;
  /** What runs there, e.g. `CartTest.addsItems`. */
  name: string;
  /** The run configuration type. */
  type: string;
  tests: boolean;
  debuggable: boolean;
  /** Whether running it can tell which lines it goes through. */
  coverable: boolean;
  /** How its test runner describes what is there; the editor only hands it back. */
  location?: unknown;
}

/** How what a line runs last ended. */
export type RunResult = "passed" | "failed";

export interface RunPlaceHandlers {
  tooltip(places: RunPlace[], result: RunResult | null): string;
  /** How the places last ended, asked when they are shown and again by `refreshRunResults`. */
  result?(places: RunPlace[]): RunResult | null;
  /** `line`, from 0, is where the places are now. */
  open(places: RunPlace[], line: number, anchor: Element): void;
}

/** A triangle to run; once a test ended, a check or a cross in a circle. */
const CIRCLE = '<circle cx="8" cy="8" r="6.2" fill="none" stroke="currentColor" stroke-width="1.4"/>';
const SHAPES: Record<RunResult | "none", string> = {
  none: '<path d="M4.5 3v10l8-5Z" fill="currentColor" stroke="currentColor" stroke-width="1.4" stroke-linejoin="round"/>',
  passed: `${CIRCLE}<path d="m5.3 8.2 1.9 1.9 3.6-3.9" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round"/>`,
  failed: `${CIRCLE}<path d="m5.8 5.8 4.4 4.4m0-4.4-4.4 4.4" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round"/>`,
};

class PlaceIcon extends GutterMarker {
  readonly places: RunPlace[];
  readonly handlers: RunPlaceHandlers;
  readonly result: RunResult | null;

  constructor(places: RunPlace[], handlers: RunPlaceHandlers) {
    super();
    this.places = places;
    this.handlers = handlers;
    this.result = handlers.result?.(places) ?? null;
  }

  override eq(other: GutterMarker): boolean {
    return other instanceof PlaceIcon && other.handlers === this.handlers && other.result === this.result && JSON.stringify(other.places) === JSON.stringify(this.places);
  }

  override toDOM(): Node {
    const button = document.createElement("span");
    button.className = this.result ? `cm-df-runPlace cm-df-runPlace-${this.result}` : "cm-df-runPlace";
    button.setAttribute("role", "button");
    const text = this.handlers.tooltip(this.places, this.result);
    button.title = text;
    button.setAttribute("aria-label", text);
    button.innerHTML = `<svg width="14" height="14" viewBox="0 0 16 16" aria-hidden="true">${SHAPES[this.result ?? "none"]}</svg>`;
    return button;
  }
}

/** Shows `places` with `handlers`; `null` takes them away. */
export const setRunPlaces = StateEffect.define<{ places: RunPlace[]; handlers: RunPlaceHandlers } | null>();

/** Asks again how the places shown last ended. */
export const refreshRunResults = StateEffect.define<null>();

/** One icon per line of a document of `count` lines at `lineStart(n)` (n from 1). */
export function runPlaceSet(
  places: RunPlace[],
  handlers: RunPlaceHandlers,
  count: number,
  lineStart: (line: number) => number,
): RangeSet<GutterMarker> {
  const byLine = new Map<number, RunPlace[]>();
  for (const place of places) {
    if (place.line < 0 || place.line >= count) continue;
    byLine.set(place.line, [...(byLine.get(place.line) ?? []), place]);
  }
  const lines = [...byLine.keys()].sort((a, b) => a - b);
  return RangeSet.of(lines.map((line) => new PlaceIcon(byLine.get(line)!, handlers).range(lineStart(line + 1))));
}

const placesField = StateField.define<RangeSet<GutterMarker>>({
  create: () => RangeSet.empty,
  update(value, transaction) {
    let next = value.map(transaction.changes);
    for (const effect of transaction.effects) {
      if (effect.is(setRunPlaces)) {
        const doc = transaction.state.doc;
        next = effect.value ? runPlaceSet(effect.value.places, effect.value.handlers, doc.lines, (line) => doc.line(line).from) : RangeSet.empty;
      } else if (effect.is(refreshRunResults)) {
        const icons: Range<GutterMarker>[] = [];
        next.between(0, transaction.state.doc.length, (from, _to, icon) => {
          if (icon instanceof PlaceIcon) icons.push(new PlaceIcon(icon.places, icon.handlers).range(from));
        });
        next = RangeSet.of(icons);
      }
    }
    return next;
  },
});

const placesTheme = EditorView.theme({
  ".cm-df-runPlaces .cm-gutterElement": { padding: "0 2px", display: "flex", alignItems: "center" },
  ".cm-df-runPlace": {
    display: "inline-flex",
    alignItems: "center",
    justifyContent: "center",
    width: "16px",
    height: "16px",
    color: "var(--df-success)",
    cursor: "pointer",
    borderRadius: "3px",
  },
  ".cm-df-runPlace-failed": { color: "var(--df-danger)" },
  ".cm-df-runPlace:hover": { backgroundColor: "var(--df-hover)" },
});

/** The gutter of what runs, right of the line numbers; it takes room only once a line has an icon. */
export function runPlaces(): Extension {
  return [
    placesField,
    gutter({
      class: "cm-df-runPlaces",
      markers: (view) => view.state.field(placesField, false) ?? RangeSet.empty,
      domEventHandlers: {
        mousedown(view, block, event) {
          const anchor = event.target instanceof Element ? event.target.closest(".cm-df-runPlace") : null;
          if (!anchor || (event as MouseEvent).button !== 0) return false;
          const line = view.state.doc.lineAt(block.from);
          view.state.field(placesField).between(line.from, line.to, (_from, _to, icon) => {
            if (!(icon instanceof PlaceIcon)) return;
            icon.handlers.open(icon.places, line.number - 1, anchor);
            return false;
          });
          event.preventDefault();
          return true;
        },
      },
    }),
    placesTheme,
  ];
}
