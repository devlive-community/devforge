// Keybindings as each system writes them; kept free of page APIs so it can be tested.

const MAC_MODIFIERS: Record<string, string> = {
  Ctrl: "⌃",
  Control: "⌃",
  Alt: "⌥",
  Option: "⌥",
  Shift: "⇧",
  Cmd: "⌘",
  Command: "⌘",
  Meta: "⌘",
  CmdOrCtrl: "⌘",
  CommandOrControl: "⌘",
};

const OTHER_MODIFIERS: Record<string, string> = {
  Control: "Ctrl",
  Option: "Alt",
  Cmd: "Meta",
  Command: "Meta",
  CmdOrCtrl: "Ctrl",
  CommandOrControl: "Ctrl",
};

const MAC_KEYS: Record<string, string> = {
  Up: "↑",
  Down: "↓",
  Left: "←",
  Right: "→",
  Enter: "↩",
  Escape: "⎋",
  Backspace: "⌫",
  Delete: "⌦",
  Tab: "⇥",
  PageUp: "⇞",
  PageDown: "⇟",
  Home: "↖",
  End: "↘",
  Plus: "+",
};

/** One keystroke (`Ctrl+Shift+O`) as this system writes it. */
export function formatKeystroke(stroke: string, mac: boolean): string {
  // `Ctrl++` is Ctrl and the plus key.
  const parts = stroke.endsWith("++") ? [...stroke.slice(0, -2).split("+"), "Plus"] : stroke.split("+");
  const key = parts.pop() ?? "";
  const modifiers = parts.map((modifier) => (mac ? MAC_MODIFIERS : OTHER_MODIFIERS)[modifier] ?? modifier);
  if (mac) return [...modifiers, MAC_KEYS[key] ?? key].join("");
  return [...modifiers, key].join("+");
}

/** The keystrokes of a key sequence (`Ctrl+K Ctrl+C`), each as this system writes it. */
export function keystrokes(keys: string, mac: boolean): string[] {
  return keys
    .split(" ")
    .filter(Boolean)
    .map((stroke) => formatKeystroke(stroke, mac));
}

/** A key sequence (`CmdOrCtrl+Shift+O`, `Ctrl+K Ctrl+C`) as this system writes it. */
export function formatKeybinding(keys: string, mac: boolean): string {
  return keystrokes(keys, mac).join(" ");
}
