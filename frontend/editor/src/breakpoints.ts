// Breakpoints and the line where the debugged program stopped, in a gutter of their own.
//
// The page owns the breakpoints (the core keeps them): it sets a file's with `setBreakpoints`,
// and hears through `onChange` when the user toggles one or edits move them to other lines.
// Lines are 1-based, as the core and debug adapters count them.

import { type EditorState, type Extension, Facet, RangeSet, RangeSetBuilder, StateEffect, StateField } from "@codemirror/state";
import { Decoration, type DecorationSet, EditorView, GutterMarker, gutter } from "@codemirror/view";

/** A breakpoint, with what the debugger made of it when a session runs. */
export interface BreakpointSpec {
  line: number;
  enabled: boolean;
  condition?: string | null;
  logMessage?: string | null;
  /** Whether a debugger could set it; unknown while none runs. */
  verified?: boolean | null;
  /** The line a debugger moved it to. */
  actualLine?: number | null;
  /** What a debugger said of it. */
  message?: string | null;
}

/** The parts of a breakpoint the user sets, as `onChange` reports them. */
export type BreakpointSetting = Pick<BreakpointSpec, "line" | "enabled" | "condition" | "logMessage">;

export interface BreakpointOptions {
  /** The user toggled a breakpoint or edits moved some: the file's breakpoints now. */
  onChange(breakpoints: BreakpointSetting[]): void;
  /** Words for the marker's tooltip. */
  describe?(spec: BreakpointSpec): string;
}

/** The kind of mark a breakpoint gets. */
export function breakpointKind(spec: BreakpointSpec): "disabled" | "invalid" | "log" | "conditional" | "plain" {
  if (!spec.enabled) return "disabled";
  if (spec.verified === false) return "invalid";
  if (spec.logMessage) return "log";
  if (spec.condition) return "conditional";
  return "plain";
}

class BreakpointMarker extends GutterMarker {
  readonly spec: BreakpointSpec;
  readonly title: string;

  constructor(spec: BreakpointSpec, title: string) {
    super();
    this.spec = spec;
    this.title = title;
  }

  // Kept through edits, and pushed down with the code by edits right at the start of its line.
  override point = true;
  override startSide = 1;
  override endSide = 1;

  override eq(other: GutterMarker): boolean {
    return (
      other instanceof BreakpointMarker &&
      other.title === this.title &&
      breakpointKind(other.spec) === breakpointKind(this.spec) &&
      other.spec.enabled === this.spec.enabled &&
      other.spec.condition === this.spec.condition &&
      other.spec.logMessage === this.spec.logMessage
    );
  }

  override toDOM(): Node {
    const mark = document.createElement("span");
    mark.className = `cm-df-breakpoint cm-df-breakpoint-${breakpointKind(this.spec)}`;
    if (this.title) mark.title = this.title;
    return mark;
  }
}

class ExecutionMarker extends GutterMarker {
  override eq(other: GutterMarker): boolean {
    return other instanceof ExecutionMarker;
  }

  override toDOM(): Node {
    const mark = document.createElement("span");
    mark.className = "cm-df-executionArrow";
    return mark;
  }
}

const executionMarker = new ExecutionMarker();
const executionLine = Decoration.line({ class: "cm-df-executionLine" });

/** Replaces the file's breakpoints. */
export const setBreakpoints = StateEffect.define<BreakpointSpec[]>();
/** Toggles the breakpoint of a line (1-based). */
export const toggleLine = StateEffect.define<number>();
/** Marks where the program stopped (1-based), or nothing. */
export const setExecutionLine = StateEffect.define<number | null>();

function lineStart(state: EditorState, line: number): number | null {
  if (line < 1 || line > state.doc.lines) return null;
  return state.doc.line(line).from;
}

function build(state: EditorState, specs: readonly BreakpointSpec[], describe: (spec: BreakpointSpec) => string) {
  const builder = new RangeSetBuilder<BreakpointMarker>();
  const sorted = [...specs].sort((a, b) => a.line - b.line);
  let last = -1;
  for (const spec of sorted) {
    const from = lineStart(state, spec.line);
    if (from === null || spec.line === last) continue;
    last = spec.line;
    builder.add(from, from, new BreakpointMarker(spec, describe(spec)));
  }
  return builder.finish();
}

/** The breakpoints of `set` over the text of `state`, on the lines they are on. */
function specsOf(set: RangeSet<BreakpointMarker>, state: EditorState): BreakpointSpec[] {
  const found: BreakpointSpec[] = [];
  const cursor = set.iter();
  while (cursor.value) {
    const line = state.doc.lineAt(cursor.from).number;
    if (found.at(-1)?.line !== line) found.push({ ...cursor.value.spec, line });
    cursor.next();
  }
  return found;
}

/** The breakpoints of `state`, on the lines they are on now. */
export function currentBreakpoints(state: EditorState): BreakpointSpec[] {
  const field = state.field(breakpointField, false);
  return field ? specsOf(field, state) : [];
}

function settings(list: BreakpointSpec[]): BreakpointSetting[] {
  return list.map(({ line, enabled, condition, logMessage }) => ({
    line,
    enabled,
    ...(condition ? { condition } : {}),
    ...(logMessage ? { logMessage } : {}),
  }));
}

/** How a marker's tooltip words its breakpoint. */
const describer = Facet.define<(spec: BreakpointSpec) => string, (spec: BreakpointSpec) => string>({
  combine: (values) => values[0] ?? ((spec) => spec.message ?? ""),
});

const breakpointField = StateField.define<RangeSet<BreakpointMarker>>({
  create: () => RangeSet.empty,
  update(set, transaction) {
    let next = set.map(transaction.changes);
    for (const effect of transaction.effects) {
      if (effect.is(setBreakpoints)) {
        next = build(transaction.state, effect.value, transaction.state.facet(describer));
      } else if (effect.is(toggleLine)) {
        // The field is being worked out: its value now is `next`.
        const all = specsOf(next, transaction.state);
        const others = all.filter((spec) => spec.line !== effect.value);
        const specs = others.length !== all.length ? others : [...others, { line: effect.value, enabled: true }];
        next = build(transaction.state, specs, transaction.state.facet(describer));
      }
    }
    return next;
  },
});

const executionField = StateField.define<{ pos: number } | null>({
  create: () => null,
  update(value, transaction) {
    let next = value && { pos: transaction.changes.mapPos(value.pos) };
    for (const effect of transaction.effects) {
      if (effect.is(setExecutionLine)) {
        const from = effect.value === null ? null : lineStart(transaction.state, effect.value);
        next = from === null ? null : { pos: from };
      }
    }
    return next;
  },
  provide: (field) =>
    EditorView.decorations.from(field, (value): DecorationSet =>
      value ? Decoration.set([executionLine.range(value.pos)]) : Decoration.none,
    ),
});

/** Toggles the breakpoint on the line of the main cursor. */
export function toggleBreakpoint(view: EditorView): boolean {
  if (!view.state.field(breakpointField, false)) return false;
  const line = view.state.doc.lineAt(view.state.selection.main.head).number;
  view.dispatch({ effects: toggleLine.of(line) });
  return true;
}

function sameLines(a: BreakpointSpec[], b: BreakpointSpec[]): boolean {
  return a.length === b.length && a.every((spec, i) => spec.line === b[i]?.line && spec.enabled === b[i]?.enabled);
}

/** The breakpoint gutter, the stopped line and their behaviour. */
export function breakpoints(options: BreakpointOptions): Extension {
  return [
    options.describe ? describer.of(options.describe) : [],
    breakpointField,
    executionField,
    gutter({
      class: "cm-df-breakpoints",
      markers: (view) => {
        const execution = view.state.field(executionField);
        const arrow = execution
          ? RangeSet.of([executionMarker.range(view.state.doc.lineAt(execution.pos).from)])
          : RangeSet.empty;
        return [view.state.field(breakpointField), arrow];
      },
      initialSpacer: () => executionMarker,
      domEventHandlers: {
        mousedown(view, block) {
          const line = view.state.doc.lineAt(block.from).number;
          view.dispatch({ effects: toggleLine.of(line) });
          return true;
        },
      },
    }),
    EditorView.updateListener.of((update) => {
      const fromPage = update.transactions.some((t) => t.effects.some((e) => e.is(setBreakpoints)));
      if (fromPage) return;
      const before = currentBreakpoints(update.startState);
      const after = currentBreakpoints(update.state);
      if (!sameLines(before, after)) options.onChange(settings(after));
    }),
  ];
}
