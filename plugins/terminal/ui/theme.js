// The terminal's colors, read from the host's design variables so it follows the theme.

/** The xterm.js names of the 16 ANSI colors. */
export const ANSI = [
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
];

/**
 * The design variable of an ANSI color: `brightBlack` → `--df-ansi-bright-black`.
 * @param {string} name
 */
export function ansiVariable(name) {
  return `--df-ansi-${name.replace(/[A-Z]/g, (c) => `-${c.toLowerCase()}`)}`;
}

/**
 * The xterm.js theme for the variables in `style` (the root's computed style); variables
 * that are not set are left out.
 * @param {{ getPropertyValue(name: string): string }} style
 * @returns {import("@xterm/xterm").ITheme}
 */
export function terminalTheme(style) {
  /** @param {string} name */
  const value = (name) => style.getPropertyValue(name).trim() || undefined;
  /** @type {Record<string, string | undefined>} */
  const theme = {
    background: value("--df-surface"),
    foreground: value("--df-fg"),
    cursor: value("--df-fg"),
    cursorAccent: value("--df-surface"),
    selectionBackground: value("--df-primary-soft"),
  };
  for (const name of ANSI) theme[name] = value(ansiVariable(name));
  return Object.fromEntries(Object.entries(theme).filter(([, v]) => v !== undefined));
}
