// Decorations from the core (crates/app/devforge-desktop/src/decorations.rs): highlighting
// and diagnostics, one layer per producer.
//
// A layer is made for one version of the document. The editor takes it when that is the
// version it has confirmed, mapping it over the typing the core has not seen yet; a layer for
// a newer version waits until the editor gets there, one for an older version is dropped (its
// producer sends a new one). From then on CodeMirror moves the decorations with every edit.

import { setDiagnostics, type Diagnostic as LintDiagnostic } from "@codemirror/lint";
import { type ChangeSet, type Extension, RangeSet, StateEffect, StateField } from "@codemirror/state";
import { Decoration, type DecorationSet, EditorView } from "@codemirror/view";

import type { DocumentSync } from "./sync.ts";

export type Severity = "error" | "warning" | "info" | "hint";

export interface Highlight {
  from: number;
  to: number;
  style: string;
}

export interface Diagnostic {
  from: number;
  to: number;
  severity: Severity;
  message: string;
  source: string | null;
  code: string | null;
}

/** What `decorations/changed` and `decorations/get` carry. */
export interface LayerParams {
  id: number;
  layer: string;
  version: number;
  highlights: Highlight[];
  diagnostics: Diagnostic[];
}

/** A layer's ranges moved over local changes the core has not seen (`local`, if any). */
export function mapLayer(
  params: LayerParams,
  local: ChangeSet | null,
): { highlights: Highlight[]; diagnostics: Diagnostic[] } {
  const length = local ? local.length : Number.POSITIVE_INFINITY;
  const inside = (item: { from: number; to: number }) => item.from >= 0 && item.from <= item.to && item.to <= length;
  const move = <T extends { from: number; to: number }>(item: T): T => {
    if (!local) return item;
    const from = local.mapPos(item.from, 1);
    const to = Math.max(from, local.mapPos(item.to, -1));
    return { ...item, from, to };
  };
  return {
    highlights: params.highlights
      .filter(inside)
      .map(move)
      .filter((h) => h.from < h.to),
    diagnostics: params.diagnostics.filter(inside).map(move),
  };
}

/** What to do with a layer for `layer` when the editor has confirmed `current`. */
export function admission(layer: number, current: number): "show" | "wait" | "drop" {
  if (layer === current) return "show";
  return layer > current ? "wait" : "drop";
}

/** The CSS class of a highlight style: `cm-df-hl-<style>`, letters and dashes only. */
export function highlightClass(style: string): string {
  return `cm-df-hl-${style.toLowerCase().replace(/[^a-z-]/g, "-")}`;
}

/** The marks of `highlights`, without those whose text was deleted before they came. */
export function highlightMarks(highlights: readonly Highlight[]): DecorationSet {
  const marks = highlights
    .filter((h) => h.from < h.to)
    .sort((a, b) => a.from - b.from || a.to - b.to)
    .map((h) => Decoration.mark({ class: highlightClass(h.style) }).range(h.from, h.to));
  return Decoration.set(marks, true);
}

interface Layer {
  highlights: DecorationSet;
  diagnostics: Diagnostic[];
}

const setLayer = StateEffect.define<{ layer: string; highlights: Highlight[]; diagnostics: Diagnostic[] }>();

const layers = StateField.define<ReadonlyMap<string, Layer>>({
  create: () => new Map(),
  update(value, transaction) {
    let next: Map<string, Layer> | null = null;
    if (transaction.docChanged) {
      next = new Map();
      for (const [name, layer] of value) {
        next.set(name, {
          highlights: layer.highlights.map(transaction.changes),
          diagnostics: layer.diagnostics.map((d) => {
            const from = transaction.changes.mapPos(d.from, 1);
            return { ...d, from, to: Math.max(from, transaction.changes.mapPos(d.to, -1)) };
          }),
        });
      }
    }
    for (const effect of transaction.effects) {
      if (!effect.is(setLayer)) continue;
      next ??= new Map(value);
      const { layer, highlights, diagnostics } = effect.value;
      next.set(layer, { highlights: highlightMarks(highlights), diagnostics });
    }
    return next ?? value;
  },
  provide: (field) => EditorView.decorations.from(field, (value) => RangeSet.join([...value.values()].map((l) => l.highlights))),
});

/** The editor extension that holds decoration layers. */
export function decorations(): Extension {
  return layers;
}

function toLint(diagnostic: Diagnostic, layer: string): LintDiagnostic {
  return {
    from: diagnostic.from,
    to: diagnostic.to,
    severity: diagnostic.severity,
    message: diagnostic.message,
    source: diagnostic.source ?? layer,
  };
}

/** Takes layers from the core for one editor, minding versions. */
export class DecorationLayers {
  readonly #view: EditorView;
  readonly #sync: DocumentSync;
  /** Layers for versions the editor has not reached, by layer name. */
  readonly #waiting = new Map<string, LayerParams>();
  readonly #stop: () => void;

  constructor(view: EditorView, sync: DocumentSync) {
    this.#view = view;
    this.#sync = sync;
    this.#stop = sync.onVersion((version) => {
      for (const [name, params] of [...this.#waiting]) {
        const decision = admission(params.version, version);
        if (decision === "wait") continue;
        this.#waiting.delete(name);
        if (decision === "show") this.#show(params);
      }
    });
  }

  apply(params: LayerParams): void {
    const decision = admission(params.version, this.#sync.version);
    if (decision === "wait") {
      this.#waiting.set(params.layer, params);
      return;
    }
    this.#waiting.delete(params.layer);
    if (decision === "show") this.#show(params);
  }

  dispose(): void {
    this.#stop();
  }

  #show(params: LayerParams): void {
    const mapped = mapLayer(params, this.#sync.unconfirmed());
    this.#view.dispatch({ effects: setLayer.of({ layer: params.layer, ...mapped }) });
    const all: LintDiagnostic[] = [];
    for (const [name, layer] of this.#view.state.field(layers)) {
      for (const diagnostic of layer.diagnostics) all.push(toLint(diagnostic, name));
    }
    this.#view.dispatch(setDiagnostics(this.#view.state, all));
  }
}
