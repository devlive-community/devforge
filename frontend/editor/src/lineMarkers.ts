// Icons a plugin puts in the gutter beside lines, each leading somewhere else (from a use to
// the declaration it uses, say). Clicking one asks the page to go there. The markers move
// with their lines as the text is edited.

import { RangeSet, StateEffect, StateField, type Extension } from "@codemirror/state";
import { EditorView, GutterMarker, gutter } from "@codemirror/view";

import type { Target } from "./language.ts";

/** One marker, as the core gives it. */
export interface LineMarkerInfo {
  /** From 1. */
  line: number;
  /** `arrow-right`, `arrow-up`, `arrow-down`, `leaf` or `plug`. */
  icon: string;
  /** The plugin whose message `tooltip` is. */
  plugin: string;
  tooltip: string;
  params: Record<string, unknown>;
  targets: Target[];
}

/** What a marker is shown with: its text when pointed at, and what clicking it does. */
export interface LineMarkerHandlers {
  tooltip(marker: LineMarkerInfo): string;
  open(marker: LineMarkerInfo, anchor: HTMLElement): void;
}

const PATHS: Record<string, string> = {
  "arrow-right": "M3 8h9M8.5 4.5 12 8l-3.5 3.5",
  "arrow-up": "M8 13V3.5M4.5 7 8 3.5 11.5 7",
  "arrow-down": "M8 3v9.5M4.5 9 8 12.5 11.5 9",
  leaf: "M3.5 12.5C3.5 7 7 3.5 12.5 3.5 12.5 9 9 12.5 3.5 12.5ZM3.5 12.5 8 8",
  plug: "M6 3v3M10 3v3M4.5 6h7v2.5a3.5 3.5 0 0 1-7 0ZM8 12v1.5",
};

class MarkerIcon extends GutterMarker {
  readonly markers: LineMarkerInfo[];
  readonly handlers: LineMarkerHandlers;

  constructor(markers: LineMarkerInfo[], handlers: LineMarkerHandlers) {
    super();
    this.markers = markers;
    this.handlers = handlers;
  }

  override eq(other: GutterMarker): boolean {
    return other instanceof MarkerIcon && other.markers === this.markers;
  }

  override toDOM(): Node {
    const box = document.createElement("div");
    box.className = "cm-df-lineMarkers-line";
    for (const marker of this.markers) {
      const button = document.createElement("span");
      button.className = "cm-df-lineMarker";
      button.setAttribute("role", "button");
      const text = this.handlers.tooltip(marker);
      button.title = text;
      button.setAttribute("aria-label", text);
      button.innerHTML = `<svg width="14" height="14" viewBox="0 0 16 16" aria-hidden="true"><path d="${PATHS[marker.icon] ?? PATHS["arrow-right"]}" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round"/></svg>`;
      button.addEventListener("mousedown", (event) => {
        event.preventDefault();
        event.stopPropagation();
        this.handlers.open(marker, button);
      });
      box.appendChild(button);
    }
    return box;
  }
}

/** Shows `markers` with `handlers`; `null` takes them away. */
export const setLineMarkers = StateEffect.define<{ markers: LineMarkerInfo[]; handlers: LineMarkerHandlers } | null>();

/** The gutter markers for `markers` in a document of `count` lines at `lineStart(n)`: one per
 * line, holding each of the line's markers. */
export function lineMarkerSet(
  markers: LineMarkerInfo[],
  handlers: LineMarkerHandlers,
  count: number,
  lineStart: (line: number) => number,
): RangeSet<GutterMarker> {
  const byLine = new Map<number, LineMarkerInfo[]>();
  for (const marker of markers) {
    if (marker.line < 1 || marker.line > count || marker.targets.length === 0) continue;
    const list = byLine.get(marker.line) ?? [];
    list.push(marker);
    byLine.set(marker.line, list);
  }
  const lines = [...byLine.keys()].sort((a, b) => a - b);
  return RangeSet.of(lines.map((line) => new MarkerIcon(byLine.get(line)!, handlers).range(lineStart(line))));
}

const markerField = StateField.define<RangeSet<GutterMarker>>({
  create: () => RangeSet.empty,
  update(value, transaction) {
    let next = value.map(transaction.changes);
    for (const effect of transaction.effects) {
      if (effect.is(setLineMarkers)) {
        const doc = transaction.state.doc;
        next = effect.value ? lineMarkerSet(effect.value.markers, effect.value.handlers, doc.lines, (line) => doc.line(line).from) : RangeSet.empty;
      }
    }
    return next;
  },
});

const markerTheme = EditorView.theme({
  ".cm-df-lineMarkers .cm-gutterElement": { padding: "0 2px" },
  ".cm-df-lineMarkers-line": { display: "flex", alignItems: "center", height: "100%", gap: "1px" },
  ".cm-df-lineMarker": {
    display: "inline-flex",
    alignItems: "center",
    justifyContent: "center",
    width: "14px",
    height: "14px",
    color: "var(--df-primary)",
    cursor: "pointer",
    borderRadius: "3px",
  },
  ".cm-df-lineMarker:hover": { backgroundColor: "var(--df-hover)" },
});

/** The marker gutter, right of the line numbers; it takes room only once a line has one. */
export function lineMarkers(): Extension {
  return [
    markerField,
    gutter({
      class: "cm-df-lineMarkers",
      markers: (view) => view.state.field(markerField, false) ?? RangeSet.empty,
    }),
    markerTheme,
  ];
}
