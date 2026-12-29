// The colors the text has in the editor, for what draws it elsewhere: the map beside it and
// pictures of it.

import { Facet } from "@codemirror/state";
import { type DecorationSet, EditorView } from "@codemirror/view";

/** A stretch of one line and the classes that color it. */
export interface Colored {
  from: number;
  to: number;
  classes: string;
}

/** Colors of lines that are not in sight, from what only decorates those that are. What it does
 * not know yet it finds out, and a transaction with an effect tells when it has; with `now` it
 * takes the time at once. */
export type LazyColors = (view: EditorView, from: number, to: number, now: boolean) => Colored[];

export const lazyColors = Facet.define<LazyColors>();

/** The highlighted stretches of `from..to`, in order; where several overlap, the last one counts
 * together with those below it. */
export function coloredIn(view: EditorView, from: number, to: number, now = false): Colored[] {
  const found: Colored[] = [];
  for (const source of view.state.facet(EditorView.decorations)) {
    const set: DecorationSet = typeof source === "function" ? source(view) : source;
    set.between(from, to, (start, end, value) => {
      const classes = (value.spec as { class?: string }).class;
      if (classes?.includes("cm-df-hl-") && start < end) found.push({ from: Math.max(start, from), to: Math.min(end, to), classes });
    });
  }
  for (const lazy of view.state.facet(lazyColors)) found.push(...lazy(view, from, to, now));
  return flat(found, from, to);
}

/** `ranges` cut so that none overlap, with the classes of all that were there. */
export function flat(ranges: readonly Colored[], from: number, to: number): Colored[] {
  const cuts = [...new Set([from, to, ...ranges.flatMap((range) => [range.from, range.to])])].sort((a, b) => a - b);
  const starts = new Map<number, Colored[]>();
  for (const range of ranges) starts.set(range.from, [...(starts.get(range.from) ?? []), range]);
  const found: Colored[] = [];
  let open: Colored[] = [];
  for (let i = 0; i + 1 < cuts.length; i += 1) {
    const [at, next] = [cuts[i]!, cuts[i + 1]!];
    open = [...open.filter((range) => range.to > at), ...(starts.get(at) ?? [])];
    if (open.length === 0) continue;
    const classes = [...new Set(open.flatMap((range) => range.classes.split(" ")))].join(" ");
    const last = found.at(-1);
    if (last && last.to === at && last.classes === classes) last.to = next;
    else found.push({ from: at, to: next, classes });
  }
  return found;
}

/** How text of some classes looks. */
export interface Look {
  color: string;
  italic: boolean;
  struck: boolean;
  opacity: number;
}

/** Asks the page how classes look in `view`, each once until the theme changes. */
export class Looks {
  readonly #view: EditorView;
  readonly #known = new Map<string, Look>();
  #theme = "";

  constructor(view: EditorView) {
    this.#view = view;
  }

  /** Whether the theme is another one than at the last call; what was known is forgotten then. */
  changed(): boolean {
    const style = getComputedStyle(this.#view.dom);
    const theme = ["--df-fg", "--df-bg", "--df-syntax-keyword", "--df-syntax-string"].map((name) => style.getPropertyValue(name)).join(" ");
    if (theme === this.#theme) return false;
    this.#theme = theme;
    this.#known.clear();
    return true;
  }

  of(classes: string): Look {
    const known = this.#known.get(classes);
    if (known) return known;
    const probe = document.createElement("span");
    probe.className = classes;
    probe.style.position = "absolute";
    // Within the editor, whose theme the colors belong to, but not in its text.
    this.#view.dom.append(probe);
    const style = getComputedStyle(probe);
    const look = {
      color: style.color,
      italic: style.fontStyle === "italic",
      struck: style.textDecorationLine.includes("line-through"),
      opacity: Number(style.opacity) || 1,
    };
    probe.remove();
    this.#known.set(classes, look);
    return look;
  }
}
