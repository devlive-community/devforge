// What the window's commands do to whole lines: comment them out, copy, move and delete them.

import {
  copyLineDown,
  deleteLine,
  moveLineDown,
  moveLineUp,
  toggleBlockComment,
  toggleComment,
} from "@codemirror/commands";
import { selectNextOccurrence } from "@codemirror/search";
import { EditorState, type Extension } from "@codemirror/state";
import type { EditorView, KeyBinding } from "@codemirror/view";

import { joinLines, sortLines, switchNaming, toggleCase, uniqueLines } from "./textTools.ts";

/** How a language writes comments: before a line, and around text. */
export interface CommentSigns {
  line: string | null;
  block: [string, string] | null;
}

/** The language data that says so to the comment commands. */
export function commentSigns({ line, block }: CommentSigns): Extension {
  if (!line && !block) return [];
  const commentTokens = {
    ...(line ? { line } : {}),
    ...(block ? { block: { open: block[0], close: block[1] } } : {}),
  };
  return EditorState.languageData.of(() => [{ commentTokens }]);
}

const COMMANDS: Record<string, (view: EditorView) => boolean> = {
  toggleComment,
  toggleBlockComment,
  duplicateLine: copyLineDown,
  deleteLine,
  moveLineUp,
  moveLineDown,
  selectNextOccurrence,
  joinLines,
  sortLines,
  uniqueLines,
  toggleCase,
  switchNaming,
};

export function isLineCommand(command: string): boolean {
  return Object.hasOwn(COMMANDS, command);
}

/** Keys CodeMirror has of its own that belong to the window's actions, which can be changed. */
const OF_THE_WINDOW = new Set([
  "Mod-/",
  "Alt-A",
  "Mod-d",
  "Shift-Mod-k",
  "Alt-ArrowUp",
  "Alt-ArrowDown",
  "Shift-Alt-ArrowUp",
  "Shift-Alt-ArrowDown",
  "Mod-f",
  "Mod-g",
  "F3",
  "Mod-Alt-g",
]);

/** `bindings` without the keys the window's keymap decides about. */
export function withoutWindowKeys(bindings: readonly KeyBinding[]): KeyBinding[] {
  return bindings.filter(({ key }) => !key || !OF_THE_WINDOW.has(key));
}

/** Whether another field than the editor is being typed in: its keys are not the editor's. */
function typingElsewhere(view: EditorView): boolean {
  const active = document.activeElement;
  if (!(active instanceof HTMLElement) || view.dom.contains(active)) return false;
  return active.matches("input, textarea") || active.isContentEditable;
}

/** Runs one of these commands; false when it did nothing. */
export function runLineCommand(view: EditorView, command: string): boolean {
  if (typingElsewhere(view)) return false;
  return COMMANDS[command]?.(view) ?? false;
}
