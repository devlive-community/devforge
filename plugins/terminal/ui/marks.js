// What the shell says of itself between its output (see backend/src/scripts): where prompts
// begin (OSC 133;A), that a command runs (C) and how it ended (D), and its folder (OSC 7). Each
// command gets a mark beside its prompt, and one can go from command to command.

/** @typedef {import("./vendor/xterm.mjs").Terminal} Terminal */
/** @typedef {import("./vendor/xterm.mjs").IMarker} Marker */
/** @typedef {{ marker: Marker, cwd: string | null, state: "waiting" | "running" | "ended" }} Command */

/**
 * The folder an OSC 7 names; null for one of another computer (a shell reached with ssh).
 * @param {string} data
 */
export function folderOf(data) {
  const path = /^file:\/\/(?:localhost)?(\/.*)$/s.exec(data)?.[1];
  if (path === undefined) return null;
  try {
    return decodeURIComponent(path);
  } catch {
    return path;
  }
}

/**
 * Where to go from the row `top`: the last of `lines` before it, or the first after it; null
 * when there is none. `lines` go down.
 * @param {number[]} lines @param {number} top @param {-1 | 1} step
 */
export function jumpFrom(lines, top, step) {
  const found = step < 0 ? lines.filter((line) => line < top).at(-1) : lines.find((line) => line > top);
  return found ?? null;
}

/**
 * Follows the shell in `terminal`.
 * @param {Terminal} terminal
 * @param {{ title: (code: number) => string, onFolder: (cwd: string) => void }} options
 */
export function followShell(terminal, { title, onFolder }) {
  /** @type {Command[]} */
  let commands = [];
  /** @type {string | null} */
  let cwd = null;
  const last = () => commands.at(-1);
  const known = () => (commands = commands.filter(({ marker }) => !marker.isDisposed));

  /** @param {Marker} marker @param {number} code */
  const mark = (marker, code) => {
    const decoration = terminal.registerDecoration({ marker, width: 1 });
    decoration?.onRender((element) => {
      element.title = title(code);
      element.setAttribute("role", "img");
      element.setAttribute("aria-label", title(code));
      // In the margin left of the text.
      Object.assign(element.style, {
        width: "3px",
        marginLeft: "-6px",
        borderRadius: "2px",
        background: code === 0 ? "var(--df-success)" : "var(--df-danger)",
      });
    });
  };

  terminal.parser.registerOscHandler(7, (data) => {
    const folder = folderOf(data);
    if (folder !== null) onFolder((cwd = folder));
    return true;
  });
  terminal.parser.registerOscHandler(133, (data) => {
    const [kind, code] = data.split(";");
    const command = last();
    if (kind === "A") {
      const marker = terminal.registerMarker(0);
      if (!marker) return true;
      // Nothing was run at the prompt before.
      if (command?.state === "waiting") {
        command.marker.dispose();
        known();
      }
      commands.push({ marker, cwd, state: "waiting" });
    } else if (kind === "C" && command?.state === "waiting") {
      command.state = "running";
    } else if (kind === "D" && command?.state === "running") {
      // The user's own setup of the shell may say all of it once more.
      command.state = "ended";
      mark(command.marker, Number(code) || 0);
    }
    return true;
  });

  return {
    /** Whether there are commands to go to. */
    any: () => known().length > 0,
    /** The folder the shell was in when the command at the buffer's row `line` began. @param {number} line */
    folderAt: (line) => known().filter(({ marker }) => marker.line <= line).at(-1)?.cwd ?? null,
    /** Shows the command before or after the first row shown. @param {-1 | 1} step */
    go(step) {
      const lines = known().map(({ marker }) => marker.line);
      const line = jumpFrom(lines, terminal.buffer.active.viewportY, step);
      if (line !== null) terminal.scrollToLine(line);
      else if (step > 0) terminal.scrollToBottom();
    },
  };
}
