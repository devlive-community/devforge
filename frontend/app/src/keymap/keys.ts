// Key presses as the core writes key sequences (crates/platform/devforge-core/src/keymap.rs):
// `Ctrl+Alt+Shift+Cmd+K`, modifiers in that order, a chord as two keystrokes with a space.
// Kept free of page APIs so it can be tested.

/** The most keystrokes a sequence has (a chord of two), as in the core. */
export const MAX_CHORD = 2;

/** What a keystroke needs from a keyboard event. */
export interface KeyPress {
  key: string;
  code: string;
  ctrlKey: boolean;
  altKey: boolean;
  shiftKey: boolean;
  metaKey: boolean;
}

/** A binding the page carries out (`keymap/bindings`). */
export interface Binding {
  sequence: string;
  action: string;
  /** The system's menu bar already runs it. */
  native: boolean;
}

const NAMED: Record<string, string> = {
  Enter: "Enter",
  NumpadEnter: "Enter",
  Escape: "Escape",
  Tab: "Tab",
  Space: "Space",
  Backspace: "Backspace",
  Delete: "Delete",
  Insert: "Insert",
  ArrowUp: "Up",
  ArrowDown: "Down",
  ArrowLeft: "Left",
  ArrowRight: "Right",
  Home: "Home",
  End: "End",
  PageUp: "PageUp",
  PageDown: "PageDown",
  NumpadAdd: "Plus",
  Minus: "-",
  NumpadSubtract: "-",
  Equal: "=",
  BracketLeft: "[",
  BracketRight: "]",
  Backslash: "\\",
  Semicolon: ";",
  Quote: "'",
  Comma: ",",
  Period: ".",
  Slash: "/",
  Backquote: "`",
};

/**
 * The key of a press by its place on the keyboard, so Option on macOS and other layouts' shifted
 * characters still name the key; `null` for a modifier alone or a key keymaps cannot hold.
 */
function keyName(press: KeyPress): string | null {
  const { code } = press;
  if (/^Key[A-Z]$/.test(code)) return code.slice(3);
  if (/^(Digit|Numpad)[0-9]$/.test(code)) return code.slice(-1);
  if (/^F([1-9]|1[0-9]|2[0-4])$/.test(code)) return code;
  if (code in NAMED) return NAMED[code] ?? null;
  // No physical code (synthetic events): fall back to the character.
  if (!code && /^[a-z0-9]$/i.test(press.key)) return press.key.toUpperCase();
  return null;
}

/** The keystroke of a press, or `null` if it is not one keymaps can hold. */
export function keystroke(press: KeyPress): string | null {
  const key = keyName(press);
  if (!key) return null;
  let out = "";
  if (press.ctrlKey) out += "Ctrl+";
  if (press.altKey) out += "Alt+";
  if (press.shiftKey) out += "Shift+";
  if (press.metaKey) out += "Cmd+";
  return out + key;
}

/** Whether a keystroke would type into a field: no modifier but Shift, and not F1–F24. */
export function typesText(stroke: string): boolean {
  const parts = stroke.split("+");
  const key = parts[parts.length - 1] ?? "";
  if (/^F\d+$/.test(key)) return false;
  return !parts.slice(0, -1).some((modifier) => modifier === "Ctrl" || modifier === "Alt" || modifier === "Cmd");
}

/** What a press did. */
export type Outcome =
  /** Run this action. */
  | { kind: "run"; action: string }
  /** The first keystroke of a chord; the next one completes it. */
  | { kind: "pending"; prefix: string }
  /** It ended a chord that matched nothing; swallow it. */
  | { kind: "swallow" }
  /** Not a binding: leave the press to the page. */
  | { kind: "none" };

/** How long a chord's first keystroke waits for the second, in milliseconds. */
export const CHORD_MS = 2000;

/**
 * Turns key presses into actions. Bindings the system's menu bar runs are left to it. In a
 * field, keystrokes that type text are left to the field.
 */
export class KeyDispatcher {
  private bindings: Binding[] = [];
  private pending: { prefix: string; at: number } | null = null;
  private readonly chordMs: number;

  constructor(chordMs = CHORD_MS) {
    this.chordMs = chordMs;
  }

  setBindings(bindings: readonly Binding[]): void {
    this.bindings = bindings.filter((binding) => !binding.native);
    this.pending = null;
  }

  /** Forgets a started chord, e.g. when the window loses focus. */
  reset(): void {
    this.pending = null;
  }

  feed(stroke: string, at: number, inField: boolean): Outcome {
    const pending = this.pending;
    this.pending = null;
    if (pending && at - pending.at <= this.chordMs) {
      const sequence = `${pending.prefix} ${stroke}`;
      const found = this.bindings.find((binding) => binding.sequence === sequence);
      return found ? { kind: "run", action: found.action } : { kind: "swallow" };
    }
    if (inField && typesText(stroke)) return { kind: "none" };
    // A chord that starts with this keystroke waits for its second; the core reports the
    // clash if a single keystroke has the same start.
    if (this.bindings.some((binding) => binding.sequence.startsWith(`${stroke} `))) {
      this.pending = { prefix: stroke, at };
      return { kind: "pending", prefix: stroke };
    }
    const found = this.bindings.find((binding) => binding.sequence === stroke);
    return found ? { kind: "run", action: found.action } : { kind: "none" };
  }
}
