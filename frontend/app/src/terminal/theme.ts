// The terminal's colors and font, read from the design tokens so it follows the theme.

import type { ITheme } from "@xterm/xterm";

const ANSI = [
  "black",
  "red",
  "green",
  "yellow",
  "blue",
  "magenta",
  "cyan",
  "white",
  "brightBlack",
  "brightRed",
  "brightGreen",
  "brightYellow",
  "brightBlue",
  "brightMagenta",
  "brightCyan",
  "brightWhite",
] as const;

/** `brightBlack` → `--df-ansi-bright-black`. */
export function ansiVariable(name: string): string {
  return `--df-ansi-${name.replace(/[A-Z]/g, (c) => `-${c.toLowerCase()}`)}`;
}

/** The theme for the values of the CSS variables in `style` (e.g. computed on the root). */
export function terminalTheme(style: Pick<CSSStyleDeclaration, "getPropertyValue">): ITheme {
  const value = (name: string) => style.getPropertyValue(name).trim() || undefined;
  const theme: Record<string, string | undefined> = {
    background: value("--df-surface"),
    foreground: value("--df-fg"),
    cursor: value("--df-fg"),
    cursorAccent: value("--df-surface"),
    selectionBackground: value("--df-primary-soft"),
  };
  for (const name of ANSI) theme[name] = value(ansiVariable(name));
  return Object.fromEntries(Object.entries(theme).filter(([, v]) => v !== undefined)) as ITheme;
}
