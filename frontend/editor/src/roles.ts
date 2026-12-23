// Undo, redo and select all from a menu, for the editor that has the focus. The browser's own
// commands do not know an editor's history or the lines it does not draw, so the editor is
// given the keys it has for them.
import { EditorView, runScopeHandlers } from "@codemirror/view";

export type EditorRole = "undo" | "redo" | "selectAll";

const KEYS: Record<EditorRole, { key: string; keyCode: number; shiftKey: boolean }> = {
  undo: { key: "z", keyCode: 90, shiftKey: false },
  redo: { key: "z", keyCode: 90, shiftKey: true },
  selectAll: { key: "a", keyCode: 65, shiftKey: false },
};

/** Carries out `role` in the editor around `element`; false when it is in none. */
export function performInEditor(role: EditorRole, element: Element | null): boolean {
  const content = element?.closest(".cm-content");
  const view = content instanceof HTMLElement ? EditorView.findFromDOM(content) : null;
  if (!view) return false;
  const mac = /Mac/.test(navigator.platform);
  const { key, keyCode, shiftKey } = KEYS[role];
  const event = new KeyboardEvent("keydown", {
    key: shiftKey ? key.toUpperCase() : key,
    keyCode,
    shiftKey,
    metaKey: mac,
    ctrlKey: !mac,
  });
  runScopeHandlers(view, event, "editor");
  return true;
}
