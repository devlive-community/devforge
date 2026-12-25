// How a macro's steps read in a list.

import type { MacroStep } from "@devforge/editor";

const NAMES: Record<string, string> = {
  ArrowLeft: "←",
  ArrowRight: "→",
  ArrowUp: "↑",
  ArrowDown: "↓",
  " ": "Space",
};

/** `step` in a few characters; `word` names what has no key: `copy`, `cut`, `paste`, a command. */
export function stepText(step: MacroStep, mac: boolean, word: (kind: string) => string): string {
  switch (step.kind) {
    case "text":
    case "replace":
      return `“${step.text.replaceAll("\n", "↵")}”`;
    case "key": {
      const name = NAMES[step.key] ?? (step.key.length === 1 ? step.key.toUpperCase() : step.key);
      const parts = mac
        ? [step.ctrl && "⌃", step.alt && "⌥", step.shift && "⇧", step.meta && "⌘"]
        : [step.ctrl && "Ctrl+", step.alt && "Alt+", step.shift && "Shift+", step.meta && "Win+"];
      return parts.filter(Boolean).join("") + name;
    }
    case "command":
      return word(step.command);
    default:
      return word(step.kind);
  }
}

/** The steps in one line, one that repeats told once with how often. */
export function summary(steps: readonly MacroStep[], mac: boolean, word: (kind: string) => string): string {
  const out: { text: string; times: number }[] = [];
  for (const step of steps) {
    const text = stepText(step, mac, word);
    const last = out.at(-1);
    if (last?.text === text) last.times += 1;
    else out.push({ text, times: 1 });
  }
  return out.map(({ text, times }) => (times > 1 ? `${text} ×${times}` : text)).join("  ");
}
