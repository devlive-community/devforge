// Macros: what the keyboard does to the text is recorded and played again elsewhere.
//
// A key is recorded once the editor carried it out, a character once it was typed. What
// depends on more than the text is recorded by what it did: a chosen completion is the text it
// put in. The mouse, and what the window's dialogs do, are not recorded. Playing is one step
// for undo, however many times the macro runs.

import { closeCompletion, completionStatus } from "@codemirror/autocomplete";
import { EditorSelection, type EditorState, type Transaction } from "@codemirror/state";
import { EditorView, ViewPlugin, runScopeHandlers } from "@codemirror/view";

export type MacroStep =
  | { kind: "text"; text: string }
  | { kind: "key"; key: string; keyCode: number; ctrl?: boolean; alt?: boolean; shift?: boolean; meta?: boolean }
  /** A completion: `before` and `after` characters around the cursor became `text`. */
  | { kind: "replace"; before: number; after: number; text: string; cursor: number }
  | { kind: "copy" }
  | { kind: "cut" }
  /** `text` is what was pasted, for when the clipboard cannot be read. */
  | { kind: "paste"; text: string }
  | { kind: "command"; command: string };

/** How often a macro runs at most in one go. */
export const MOST_TIMES = 1000;

interface Recording {
  steps: MacroStep[];
  /** How many steps there were before each change that undoes on its own. */
  marks: number[];
  /** The undo group of the last change. */
  group: string | null;
  /** How many steps there were before the key being handled. */
  base: number;
}

let recording: Recording | null = null;
/** The undo group of the macro being played. */
let playing: string | null = null;
let played = 0;

export function macroRecording(): boolean {
  return recording !== null;
}

export function startMacro(): void {
  recording = { steps: [], marks: [], group: null, base: 0 };
}

/** Ends the recording and gives its steps; `null` when none was going on. */
export function stopMacro(): MacroStep[] | null {
  const done = recording;
  recording = null;
  return done && joined(done.steps);
}

/** `steps` with characters typed after each other in one. */
export function joined(steps: readonly MacroStep[]): MacroStep[] {
  const out: MacroStep[] = [];
  for (const step of steps) {
    const last = out.at(-1);
    if (step.kind === "text" && last?.kind === "text") out[out.length - 1] = { kind: "text", text: last.text + step.text };
    else out.push(step);
  }
  return out;
}

function add(step: MacroStep): void {
  if (!recording) return;
  recording.base = recording.steps.length;
  recording.steps.push(step);
}

/** Notes a command of the window that the editor carried out. */
export function noteCommand(command: string): void {
  add({ kind: "command", command });
}

/** The undo group playing gives its changes, if a macro is played. */
export function macroGroup(): string | null {
  return playing;
}

/** Notes a change of the user's and the group it undoes with. */
export function noteChange(transaction: Transaction, group: string | null): void {
  if (!recording || playing) return;
  if (group === null || group !== recording.group) recording.marks.push(recording.base);
  recording.group = group;
  if (transaction.isUserEvent("input.complete")) {
    const step = replacement(transaction);
    if (step) add(step);
  }
}

/** Undoing while recording takes back the steps that made the change, too. */
export function noteUndo(): void {
  const mark = recording?.marks.pop();
  if (!recording || mark === undefined) return;
  recording.steps.length = Math.min(recording.steps.length, mark);
  recording.group = null;
}

/** What a completion did around the cursor. */
function replacement(transaction: Transaction): MacroStep | null {
  const head = transaction.startState.selection.main.head;
  let step: MacroStep | null = null;
  transaction.changes.iterChanges((from, to, start, _end, inserted) => {
    if (from > head || to < head) return;
    const text = inserted.toString();
    const cursor = Math.min(Math.max(transaction.state.selection.main.head - start, 0), text.length);
    step = { kind: "replace", before: head - from, after: to - head, text, cursor };
  });
  return step;
}

/** Keys that choose in the list of completions, or close it. */
const LIST_KEYS = new Set(["ArrowUp", "ArrowDown", "PageUp", "PageDown", "Enter", "Tab", "Escape"]);
/** With Ctrl or Command: undoing takes steps back, saving and searching leave the text. */
const LEFT_OUT = new Set(["z", "y", "s", "f"]);

/** Where Alt types signs; elsewhere it makes a shortcut. */
const MAC = typeof navigator !== "undefined" && /Mac/.test(navigator.platform);

/** Listens to the keyboard and the clipboard while a macro is recorded. */
export function macroRecorder() {
  return ViewPlugin.define((view) => {
    /** Whether the key being handled went to the list of completions. */
    let listed = false;
    const within = (event: Event) => recording !== null && event.target instanceof Node && view.contentDOM.contains(event.target);
    const before = (event: Event) => {
      if (!recording || !within(event)) return;
      recording.base = recording.steps.length;
      if (event instanceof KeyboardEvent) listed = completionStatus(view.state) === "active" && LIST_KEYS.has(event.key);
    };
    const key = (event: KeyboardEvent) => {
      if (!within(event) || event.isComposing || event.keyCode === 229) return;
      const { key: name, keyCode, ctrlKey, altKey, shiftKey, metaKey } = event;
      const chord = ctrlKey || metaKey;
      if (event.defaultPrevented) {
        if (listed || (chord && LEFT_OUT.has(name.toLowerCase()))) return;
        const flags = { ...(ctrlKey && { ctrl: true }), ...(altKey && { alt: true }), ...(shiftKey && { shift: true }), ...(metaKey && { meta: true }) };
        add({ kind: "key", key: name, keyCode, ...flags });
      } else if ([...name].length === 1 && (!(chord || (altKey && !MAC)) || event.getModifierState("AltGraph")) && !view.state.readOnly) {
        add({ kind: "text", text: name });
      }
    };
    const composed = (event: CompositionEvent) => {
      if (within(event) && event.data) add({ kind: "text", text: event.data });
    };
    const clip = (event: ClipboardEvent) => {
      if (!within(event)) return;
      if (event.type === "paste") add({ kind: "paste", text: event.clipboardData?.getData("text/plain") ?? "" });
      else add({ kind: event.type === "cut" ? "cut" : "copy" });
    };
    const { dom } = view;
    // First before the editor sees the key, then once it is done with it.
    dom.addEventListener("keydown", before, true);
    dom.addEventListener("keydown", key);
    dom.addEventListener("compositionend", composed, true);
    for (const name of ["copy", "cut", "paste"] as const) dom.addEventListener(name, clip, true);
    return {
      destroy() {
        dom.removeEventListener("keydown", before, true);
        dom.removeEventListener("keydown", key);
        dom.removeEventListener("compositionend", composed, true);
        for (const name of ["copy", "cut", "paste"] as const) dom.removeEventListener(name, clip, true);
      },
    };
  });
}

/** What a copy takes: the selected texts, or the cursors' whole lines when nothing is selected. */
interface Clip {
  parts: string[];
  lines: boolean;
}

function copied(state: EditorState): { clip: Clip; ranges: { from: number; to: number }[] } {
  const selected = state.selection.ranges.filter((range) => !range.empty);
  if (selected.length > 0) return { clip: { parts: selected.map((r) => state.sliceDoc(r.from, r.to)), lines: false }, ranges: selected.map(({ from, to }) => ({ from, to })) };
  const ranges: { from: number; to: number }[] = [];
  const parts: string[] = [];
  for (const { head } of state.selection.ranges) {
    const line = state.doc.lineAt(head);
    if (ranges.at(-1)?.from === line.from) continue;
    ranges.push({ from: line.from, to: Math.min(line.to + 1, state.doc.length) });
    parts.push(line.text);
  }
  return { clip: { parts, lines: true }, ranges };
}

function type(view: EditorView, text: string): void {
  const { from, to } = view.state.selection.main;
  const insert = () => view.state.update(view.state.replaceSelection(text), { userEvent: "input.type", scrollIntoView: true });
  // Closing brackets and the like take it first, as when it is typed.
  if (view.state.facet(EditorView.inputHandler).some((handler) => handler(view, from, to, text, insert))) return;
  view.dispatch(insert());
}

function paste(view: EditorView, clip: Clip): void {
  const { state } = view;
  const each = clip.parts.length === state.selection.ranges.length ? clip.parts : null;
  let at = 0;
  view.dispatch(
    state.changeByRange((range) => {
      const text = each ? (each[at++] ?? "") : clip.parts.join("\n");
      const insert = state.toText(clip.lines ? `${text}\n` : text);
      const from = clip.lines && range.empty ? state.doc.lineAt(range.head).from : range.from;
      const cursor = clip.lines && range.empty ? range.head + insert.length : from + insert.length;
      return { changes: { from, to: clip.lines && range.empty ? from : range.to, insert }, range: EditorSelection.cursor(cursor) };
    }),
    { userEvent: "input.paste", scrollIntoView: true },
  );
}

/**
 * Plays `steps` `times` times at the cursor of `view`; `clipboard` is what a paste puts in
 * before the macro copied something itself. `run` carries out the window's commands. Stops
 * early once a run changes nothing. False when the text cannot be changed.
 */
export function playMacro(view: EditorView, steps: readonly MacroStep[], times: number, clipboard: string | null, run: (command: string) => void): boolean {
  if (view.state.readOnly || recording) return false;
  let clip: Clip | null = clipboard === null ? null : { parts: [clipboard], lines: false };
  playing = `macro:${++played}`;
  try {
    for (let time = 0; time < Math.min(times, MOST_TIMES); time++) {
      const { doc, selection } = view.state;
      for (const step of steps) {
        switch (step.kind) {
          case "text":
            for (const char of step.text) type(view, char);
            break;
          case "key": {
            const { key, keyCode } = step;
            const flags = { ctrlKey: step.ctrl === true, altKey: step.alt === true, shiftKey: step.shift === true, metaKey: step.meta === true };
            runScopeHandlers(view, new KeyboardEvent("keydown", { key, keyCode, ...flags }), "editor");
            break;
          }
          case "replace": {
            const { head } = view.state.selection.main;
            const from = Math.max(0, head - step.before);
            const to = Math.min(view.state.doc.length, head + step.after);
            view.dispatch({ changes: { from, to, insert: step.text }, selection: { anchor: from + step.cursor }, userEvent: "input" });
            break;
          }
          case "copy":
            clip = copied(view.state).clip;
            break;
          case "cut": {
            const { clip: taken, ranges } = copied(view.state);
            clip = taken;
            view.dispatch({ changes: ranges, userEvent: "delete.cut" });
            break;
          }
          case "paste":
            paste(view, clip ?? { parts: [step.text], lines: false });
            break;
          case "command":
            run(step.command);
            break;
        }
      }
      if (view.state.doc.eq(doc) && view.state.selection.eq(selection)) break;
    }
  } finally {
    playing = null;
  }
  closeCompletion(view);
  view.dispatch({ effects: EditorView.scrollIntoView(view.state.selection.main.head) });
  view.focus();
  return true;
}
