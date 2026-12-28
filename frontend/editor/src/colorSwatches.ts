// A swatch before each color in the text; a press on one asks for another color.

import { type Extension, Facet, type Range } from "@codemirror/state";
import { Decoration, type DecorationSet, EditorView, ViewPlugin, type ViewUpdate, WidgetType } from "@codemirror/view";

import { type ColorPlaces, type FoundColor, colorsIn } from "./colors.ts";

export interface ColorSource {
  places: ColorPlaces;
  /** Names a swatch, for `text`. */
  label: (text: string) => string;
  /** A swatch was pressed; `anchor` is where it is on screen. */
  onPick: (found: FoundColor, anchor: DOMRect) => void;
}

/** Where the colors of the file are and what a press does; without it nothing is drawn. */
export const colorSource = Facet.define<ColorSource, ColorSource | null>({ combine: (given) => given[0] ?? null });

/** Longer lines are generated ones. */
const LONGEST = 5000;

class Swatch extends WidgetType {
  readonly found: FoundColor;
  readonly source: ColorSource;
  constructor(found: FoundColor, source: ColorSource) {
    super();
    this.found = found;
    this.source = source;
  }
  override eq(other: Swatch): boolean {
    return other.found.text === this.found.text && other.source === this.source;
  }
  toDOM(view: EditorView): HTMLElement {
    const dom = document.createElement("span");
    dom.className = "cm-df-color";
    dom.setAttribute("role", "button");
    dom.setAttribute("aria-label", this.source.label(this.found.text));
    const { r, g, b, a } = this.found.color;
    const fill = document.createElement("span");
    fill.style.backgroundColor = `rgb(${r} ${g} ${b} / ${a})`;
    dom.append(fill);
    dom.addEventListener("mousedown", (event) => {
      if (event.button !== 0) return;
      event.preventDefault();
      if (view.state.readOnly) return;
      // The text before may have moved since this was drawn.
      const from = view.posAtDOM(dom);
      this.source.onPick({ ...this.found, from, to: from + this.found.text.length }, dom.getBoundingClientRect());
    });
    return dom;
  }
  override ignoreEvent(): boolean {
    return true;
  }
}

function drawn(view: EditorView): DecorationSet {
  const source = view.state.facet(colorSource);
  if (!source) return Decoration.none;
  const swatches: Range<Decoration>[] = [];
  let after = -1;
  for (const { from, to } of view.visibleRanges) {
    for (let at = from; at <= to; ) {
      const line = view.state.doc.lineAt(at);
      at = line.to + 1;
      // Folded text parts one line in two ranges.
      if (line.from <= after || line.length > LONGEST) continue;
      after = line.from;
      for (const found of colorsIn(line.text, source.places))
        swatches.push(Decoration.widget({ widget: new Swatch(found, source), side: -1 }).range(line.from + found.from));
    }
  }
  return Decoration.set(swatches);
}

export function colorSwatches(): Extension {
  return [
    ViewPlugin.fromClass(
      class {
        decorations: DecorationSet;
        constructor(view: EditorView) {
          this.decorations = drawn(view);
        }
        update(update: ViewUpdate) {
          if (update.docChanged || update.viewportChanged) this.decorations = drawn(update.view);
        }
      },
      { decorations: (plugin) => plugin.decorations },
    ),
    EditorView.theme({
      ".cm-df-color": {
        display: "inline-block",
        width: "0.8em",
        height: "0.8em",
        marginRight: "0.3em",
        verticalAlign: "-0.05em",
        borderRadius: "2px",
        overflow: "hidden",
        cursor: "pointer",
        boxShadow: "0 0 0 1px var(--df-border)",
        // What a color that lets through is seen on.
        background: "conic-gradient(var(--df-border) 25%, transparent 0 50%, var(--df-border) 0 75%, transparent 0) 0 0 / 0.4em 0.4em",
      },
      ".cm-df-color > span": { display: "block", width: "100%", height: "100%" },
    }),
  ];
}
