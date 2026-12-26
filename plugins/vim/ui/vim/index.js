// Vim's keys for the text editors: what the browser calls a key, in the engine's words.

import { createVim, newShared } from "./engine.js";

const MODES = { normal: "mode.normal", insert: "mode.insert", visual: "mode.visual", lines: "mode.lines" };

/** The engine's name of a pressed key; null for one that is never Vim's. */
export function nameOf(event, controlKeys) {
  const { key } = event;
  if (event.metaKey || key === "Shift" || key === "Control" || key === "Alt" || key === "Meta") return null;
  // On some keyboards brackets and others are written with both held.
  const writes = event.getModifierState?.("AltGraph") === true;
  if (writes) return key;
  if (event.altKey) return null;
  if (!event.ctrlKey) return key;
  if (key === "[") return "C-[";
  return controlKeys && !event.shiftKey ? `C-${key.toLowerCase()}` : null;
}

export default function define(sdk) {
  // Registers and the last search are the same in every editor of the window.
  const shared = newShared();
  return function attach(editor, settings) {
    const vim = createVim(
      { ...editor, show: ({ mode, block, line }) => editor.show({ mode: sdk.t(MODES[mode]), block, line }) },
      shared,
    );
    return {
      key(event) {
        const name = nameOf(event, settings.controlKeys !== false);
        return name !== null && vim.key(name);
      },
      typing: vim.typing,
      moved: vim.moved,
    };
  };
}
