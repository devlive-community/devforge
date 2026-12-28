// The terminal panel: the user's shell in pseudo terminals run by this plugin's own process
// (backend/), drawn with xterm.js, in tabs,
// alone or side by side. Files and web addresses in their output open with a click.
//
// The host loads this file as a UI module: the default export gets the SDK and returns the
// component. Everything the panel needs is in this plugin; it styles itself with the host's
// components and design variables, and talks to its process through `sdk.backend`:
// calls `create`, `list`, `replay`, `write`, `resize`, `close`, and events `output`
// (`{id, offset, data}`, data in base64), `exit` (`{id, code}`) and `opened` (a terminal another
// plugin opened).

import { FitAddon } from "./vendor/addon-fit.mjs";
import { Terminal } from "./vendor/xterm.mjs";
import { lineAt, rangeOf } from "./links.js";
import { followShell } from "./marks.js";
import { NO_TABS, add as addTabs, focus, remove, resize, split, tabOf } from "./tabs.js";
import { terminalTheme } from "./theme.js";

/** @typedef {import("@devforge/plugin-ui").PluginUiSdk} PluginUiSdk */
/** @typedef {{ id: number, title: string, cwd: string, exitCode: number | null }} PtyInfo */
/** @typedef {{ id: number, offset: number, data: string }} Output */
/** @typedef {import("./tabs.js").Tab} Tab */
/** @typedef {import("./tabs.js").Tabs & { terminals: PtyInfo[], loaded: boolean }} State */

/** The window's terminals; kept while the panel is hidden, the shells keep running. */
const store = (() => {
  /** @type {State} */
  let state = { ...NO_TABS, terminals: [], loaded: false };
  /** @type {Set<() => void>} */
  const listeners = new Set();
  return {
    get: () => state,
    /** @param {Partial<State> | ((state: State) => Partial<State>)} change */
    set(change) {
      state = { ...state, ...(typeof change === "function" ? change(state) : change) };
      for (const listener of listeners) listener();
    },
    /** @param {() => void} listener */
    subscribe(listener) {
      listeners.add(listener);
      return () => void listeners.delete(listener);
    },
  };
})();

/** xterm.js's stylesheet, added to the page once. */
/** @type {Promise<void> | undefined} */
let styled;
function addStyles() {
  styled ??= fetch(new URL("./vendor/xterm.css", import.meta.url))
    .then((response) => response.text())
    .then((css) => {
      const style = document.createElement("style");
      style.dataset["plugin"] = "org.devlive.devforge.terminal";
      style.textContent = css;
      document.head.append(style);
    });
  return styled;
}

const root = () => getComputedStyle(document.documentElement);

/** @param {string} text base64 */
function bytesOf(text) {
  const binary = atob(text);
  const bytes = new Uint8Array(binary.length);
  for (let i = 0; i < binary.length; i++) bytes[i] = binary.charCodeAt(i);
  return bytes;
}

/**
 * A small line icon.
 * @param {PluginUiSdk["React"]} React
 * @param {string} path
 */
function icon(React, path) {
  return React.createElement(
    "svg",
    { width: 14, height: 14, viewBox: "0 0 24 24", fill: "none", stroke: "currentColor", strokeWidth: 2, strokeLinecap: "round", strokeLinejoin: "round", "aria-hidden": true },
    React.createElement("path", { d: path }),
  );
}

const PLUS = "M12 5v14M5 12h14";
const CLOSE = "M18 6 6 18M6 6l12 12";
const SPLIT = "M5 4h14a1 1 0 0 1 1 1v14a1 1 0 0 1-1 1H5a1 1 0 0 1-1-1V5a1 1 0 0 1 1-1zM12 4v16";
const UP = "m18 15-6-6-6 6";
const DOWN = "m6 9 6 6 6-6";
const PROMPT = "m4 17 6-6-6-6M12 19h8";

/** @param {PluginUiSdk} sdk */
export default function define(sdk) {
  const { React, t, backend } = sdk;
  const ui = /** @type {Record<string, any>} */ (sdk.ui);
  const h = React.createElement;

  /** The message for a failed call: the core's code in the plugin's words. */
  const describe = (/** @type {unknown} */ reason) => {
    const error = /** @type {{ error?: { code?: string, params?: Record<string, unknown> } } | null} */ (reason)?.error;
    const code = error?.code ?? String(reason);
    const key = `error.${code}`;
    const text = t(key, error?.params ?? {});
    return text === key ? t("error.unknown", { code }) : text;
  };
  const report = (/** @type {unknown} */ reason) => ui["toast"]({ title: describe(reason), tone: "danger" });

  /** The commands of each terminal shown, to go through. @type {Map<number, ReturnType<typeof followShell>>} */
  const shells = new Map();

  /** A new terminal, in a tab of its own or to the right of the one `beside`. @param {number | null} [beside] */
  async function newTerminal(beside = null) {
    try {
      const cwd = store.get().terminals.find((info) => info.id === beside)?.cwd;
      const info = /** @type {PtyInfo} */ (await backend.call("create", cwd ? { cwd } : {}));
      store.set((state) => ({
        terminals: [...state.terminals, info],
        ...(beside === null ? addTabs(state, [info.id]) : split(state, beside, info.id)),
      }));
    } catch (reason) {
      report(reason);
    }
  }

  /** Shows the last of `terminals` that is not listed yet. @param {PtyInfo[]} terminals */
  function add(terminals) {
    store.set((state) => {
      const added = terminals.filter((info) => !state.terminals.some((known) => known.id === info.id));
      return { terminals: [...state.terminals, ...added], ...addTabs(state, added.map((info) => info.id)) };
    });
  }

  /** Lists the window's terminals: other plugins may have opened some while the panel was hidden. */
  async function load() {
    const first = !store.get().loaded;
    store.set({ loaded: true });
    try {
      const terminals = /** @type {PtyInfo[]} */ (await backend.call("list"));
      if (first && terminals.length === 0) return newTerminal();
      add(terminals);
    } catch (reason) {
      if (first) store.set({ loaded: false });
      report(reason);
    }
  }

  /** @param {number} id */
  function closeTerminal(id) {
    store.set((state) => ({ terminals: state.terminals.filter((info) => info.id !== id), ...remove(state, id) }));
    // Already ended if it fails.
    backend.call("close", { id }).catch(() => {});
  }

  /** @param {number} id @param {number} exitCode */
  function markExited(id, exitCode) {
    store.set((state) => ({ terminals: state.terminals.map((info) => (info.id === id ? { ...info, exitCode } : info)) }));
  }

  /**
   * One terminal: xterm.js showing the shell's output and sending what is typed. It takes the
   * keys when it is `focused`, and stands at `order` with `weight` of the width.
   */
  function TerminalView(/** @type {{ info: PtyInfo, visible: boolean, focused: boolean, order: number, weight: number }} */ { info, visible, focused, order, weight }) {
    const host = React.useRef(/** @type {HTMLDivElement | null} */ (null));
    const term = React.useRef(/** @type {Terminal | null} */ (null));
    const fitNow = React.useRef(() => {});

    React.useEffect(() => {
      const parent = host.current;
      if (!parent) return;
      const { id } = info;
      const terminal = new Terminal({
        fontFamily: root().getPropertyValue("--font-mono").trim() || "monospace",
        fontSize: 13,
        lineHeight: 1.2,
        cursorBlink: true,
        scrollback: 10_000,
        theme: terminalTheme(root()),
        // Prompts made for a dark screen stay readable on a light one.
        minimumContrastRatio: 4.5,
        // For the marks beside commands.
        allowProposedApi: true,
      });
      const fit = new FitAddon();
      terminal.loadAddon(fit);
      terminal.open(parent);
      term.current = terminal;
      const start = info.cwd;
      const shell = followShell(terminal, {
        title: (code) => (code === 0 ? t("terminal.succeeded") : t("terminal.failed", { code })),
        // A terminal beside this one starts where this one is.
        onFolder: (cwd) => store.set((state) => ({ terminals: state.terminals.map((known) => (known.id === id && known.cwd !== cwd ? { ...known, cwd } : known)) })),
      });
      shells.set(id, shell);
      terminal.attachCustomKeyEventHandler((event) => {
        const up = event.key === "ArrowUp";
        const jump = (event.metaKey !== event.ctrlKey) && !event.altKey && !event.shiftKey && (up || event.key === "ArrowDown");
        // A program with a screen of its own gets its keys.
        if (!jump || terminal.buffer.active.type !== "normal" || !shell.any()) return true;
        event.preventDefault();
        if (event.type === "keydown") shell.go(up ? -1 : 1);
        return false;
      });

      // Output: the kept scrollback, then live output from where it ended, until the shell
      // ends. Events that arrive before the replay wait for it.
      let shown = -1;
      /** @type {Output[]} */
      let waiting = [];
      /** @type {number | null} */
      let endedEarly = null;
      /** @param {Output} chunk */
      const show = (chunk) => {
        const bytes = bytesOf(chunk.data);
        const skip = shown - chunk.offset;
        if (skip >= bytes.length) return;
        terminal.write(skip > 0 ? bytes.subarray(skip) : bytes);
        shown = chunk.offset + bytes.length;
      };
      /** @param {number} code */
      const exited = (code) => {
        terminal.write(`\r\n\x1b[2m${t("terminal.exited", { code })}\x1b[0m\r\n`);
        markExited(id, code);
      };
      const stopOutput = backend.on("output", (data) => {
        const chunk = /** @type {Output} */ (data);
        if (chunk.id !== id) return;
        if (shown < 0) waiting.push(chunk);
        else show(chunk);
      });
      const stopExit = backend.on("exit", (data) => {
        const ended = /** @type {{ id: number, code: number }} */ (data);
        if (ended.id !== id) return;
        if (shown < 0) endedEarly = ended.code;
        else exited(ended.code);
      });
      let live = true;
      backend.call("replay", { id }).then(
        (data) => {
          if (!live) return;
          const replay = /** @type {{ data: string, offset: number, exitCode: number | null }} */ (data);
          terminal.write(bytesOf(replay.data));
          shown = replay.offset;
          for (const chunk of waiting) show(chunk);
          waiting = [];
          const code = replay.exitCode ?? endedEarly;
          if (code !== null) exited(code);
        },
        () => {
          // Closed meanwhile.
        },
      );

      // What is typed goes out in order, gathered while a write is under way.
      let typed = "";
      let sending = false;
      const send = () => {
        if (sending || typed === "") return;
        const data = typed;
        typed = "";
        sending = true;
        backend
          .call("write", { id, data })
          // The shell ended: nothing takes input any more.
          .catch(() => {})
          .finally(() => {
            sending = false;
            send();
          });
      };
      const typing = terminal.onData((data) => {
        typed += data;
        send();
      });

      // The shell's screen follows the size of the panel.
      let size = { cols: 0, rows: 0 };
      fitNow.current = () => {
        if (parent.offsetWidth === 0 || parent.offsetHeight === 0) return;
        fit.fit();
        if (terminal.cols === size.cols && terminal.rows === size.rows) return;
        size = { cols: terminal.cols, rows: terminal.rows };
        backend.call("resize", { id, ...size }).catch(() => {});
      };
      let frame = 0;
      const resized = new ResizeObserver(() => {
        cancelAnimationFrame(frame);
        frame = requestAnimationFrame(() => fitNow.current());
      });
      resized.observe(parent);
      // Fonts and styles may arrive after the first fit.
      void addStyles().then(() => fitNow.current());

      // Files and web addresses open with a click. A program that takes the mouse itself (an
      // editor, a pager) keeps plain clicks: there they open with Cmd or Ctrl.
      const linked = terminal.registerLinkProvider({
        provideLinks(y, callback) {
          const { text, cells } = lineAt(terminal.buffer.active, y);
          if (text === "") return callback(undefined);
          sdk.linksIn(text, shell.folderAt(y - 1) ?? start).then(
            (links) =>
              callback(
                links.flatMap(({ start, end, open }) => {
                  const range = rangeOf(cells, start, end);
                  if (!range) return [];
                  const activate = (/** @type {MouseEvent} */ event) => {
                    const taken = terminal.modes.mouseTrackingMode !== "none";
                    if (event.button === 0 && (!taken || event.metaKey || event.ctrlKey)) open();
                  };
                  return [{ range, text: text.slice(start, end), activate }];
                }),
              ),
            () => callback(undefined),
          );
        },
      });
      const used = () => store.set((state) => focus(state, id));
      parent.addEventListener("focusin", used);

      // The colors follow the host's theme.
      const themed = new MutationObserver(() => {
        terminal.options.theme = terminalTheme(root());
      });
      themed.observe(document.documentElement, { attributes: true, attributeFilter: ["class", "style"] });

      return () => {
        live = false;
        stopOutput();
        stopExit();
        cancelAnimationFrame(frame);
        resized.disconnect();
        themed.disconnect();
        parent.removeEventListener("focusin", used);
        linked.dispose();
        typing.dispose();
        shells.delete(id);
        terminal.dispose();
        term.current = null;
      };
      // One xterm.js per terminal; its output arrives through attach.
    }, [info.id]);

    React.useEffect(() => {
      if (!visible) return;
      fitNow.current();
      if (focused) term.current?.focus();
    }, [visible, focused]);

    return h("div", {
      ref: host,
      role: "group",
      "aria-label": info.title,
      "data-terminal": info.id,
      style: { flex: `${weight} 1 0`, order, minHeight: 0, minWidth: 0, overflow: "hidden", padding: "4px 0 4px 8px", display: visible ? "block" : "none" },
    });
  }

  /** The border right of the terminal `id`, which moves with the mouse and the arrow keys. */
  function Border(/** @type {{ id: number, next: number, share: number, order: number }} */ { id, next, share, order }) {
    const [hover, setHover] = React.useState(false);
    const move = (/** @type {import("react").PointerEvent<HTMLElement>} */ event) => {
      if (!event.currentTarget.hasPointerCapture(event.pointerId)) return;
      const box = (/** @type {number} */ of) => event.currentTarget.parentElement?.querySelector(`[data-terminal="${of}"]`)?.getBoundingClientRect();
      const [left, right] = [box(id), box(next)];
      if (left && right) store.set((state) => resize(state, id, (event.clientX - left.left) / (right.right - left.left)));
    };
    return h(
      "div",
      {
        role: "separator",
        tabIndex: 0,
        "aria-label": t("terminal.resize"),
        "aria-orientation": "vertical",
        "aria-valuenow": Math.round(share * 100),
        onPointerDown: (/** @type {import("react").PointerEvent<HTMLElement>} */ event) => event.currentTarget.setPointerCapture(event.pointerId),
        onPointerMove: move,
        onPointerEnter: () => setHover(true),
        onPointerLeave: () => setHover(false),
        onFocus: () => setHover(true),
        onBlur: () => setHover(false),
        onKeyDown: (/** @type {import("react").KeyboardEvent} */ event) => {
          const step = event.key === "ArrowLeft" ? -0.05 : event.key === "ArrowRight" ? 0.05 : 0;
          if (step === 0) return;
          event.preventDefault();
          store.set((state) => resize(state, id, share + step));
        },
        // Wider to the mouse than to the eye.
        style: { order, flexShrink: 0, width: 7, margin: "0 -3px", zIndex: 1, cursor: "col-resize", outline: "none", display: "flex", justifyContent: "center" },
      },
      h("div", { style: { width: 1, background: hover ? "var(--df-primary)" : "var(--df-border)" } }),
    );
  }

  /** A tab: the name of its terminal used last, whose close button shows on hover. */
  function TabButton(/** @type {{ info: PtyInfo, panes: number, index: number, count: number, active: boolean }} */ { info, panes, index, count, active }) {
    const [hover, setHover] = React.useState(false);
    const title = count > 1 ? `${info.title} (${index + 1})` : info.title;
    let color = active || hover ? "var(--df-fg)" : "var(--df-fg-muted)";
    if (info.exitCode !== null) color = "var(--df-fg-subtle)";
    return h(
      "div",
      {
        role: "tab",
        "aria-selected": active,
        tabIndex: -1,
        title,
        onClick: () => store.set((state) => focus(state, info.id)),
        onAuxClick: (/** @type {MouseEvent} */ event) => event.button === 1 && closeTerminal(info.id),
        onMouseEnter: () => setHover(true),
        onMouseLeave: () => setHover(false),
        style: {
          display: "flex",
          alignItems: "center",
          gap: 6,
          height: 24,
          maxWidth: 192,
          padding: "0 2px 0 8px",
          borderRadius: "var(--df-radius-control)",
          fontSize: 12,
          cursor: "default",
          color,
          background: active ? "var(--df-active)" : hover ? "var(--df-hover)" : "transparent",
        },
      },
      icon(React, PROMPT),
      h("span", { style: { overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" } }, title),
      panes > 1 && h("span", { style: { color: "var(--df-fg-subtle)" } }, panes),
      h(ui["IconButton"], {
        size: "sm",
        label: t("terminal.close"),
        noTooltip: true,
        icon: icon(React, CLOSE),
        style: { width: 20, height: 20, visibility: hover || active ? "visible" : "hidden" },
        onClick: (/** @type {MouseEvent} */ event) => {
          event.stopPropagation();
          closeTerminal(info.id);
        },
      }),
    );
  }

  return function TerminalPanel() {
    const state = React.useSyncExternalStore(store.subscribe, store.get);

    React.useEffect(() => {
      const stop = backend.on("opened", (info) => add([/** @type {PtyInfo} */ (info)]));
      void load();
      return stop;
    }, []);

    const { terminals, tabs, active, loaded } = state;
    const front = tabOf(state, active);
    /** @type {any} */
    let body;
    if (terminals.length > 0) {
      const panes = front?.panes ?? [];
      const views = terminals.map((info) => {
        // Every view keeps its place among the others, so that none is made anew by a split.
        const at = panes.findIndex((pane) => pane.id === info.id);
        return h(TerminalView, { key: info.id, info, visible: at >= 0, focused: info.id === active, order: at * 2, weight: panes[at]?.weight ?? 1 });
      });
      const borders = panes.slice(0, -1).map((pane, at) => {
        const next = /** @type {import("./tabs.js").Pane} */ (panes[at + 1]);
        return h(Border, { key: `border-${pane.id}`, id: pane.id, next: next.id, share: pane.weight / (pane.weight + next.weight), order: at * 2 + 1 });
      });
      body = h("div", { style: { display: "flex", flex: "1 1 0", minHeight: 0, minWidth: 0 } }, views, borders);
    } else {
      body = h(
        "div",
        { style: { flex: "1 1 0", display: "flex", alignItems: "center", justifyContent: "center" } },
        loaded
          ? h(ui["Empty"], {
              icon: icon(React, PROMPT),
              title: t("terminal.none"),
              action: h(ui["Button"], { size: "sm", variant: "primary", onClick: () => void newTerminal() }, t("terminal.new")),
            })
          : h(ui["Spinner"], {}),
      );
    }
    return h(
      "div",
      { style: { display: "flex", flexDirection: "column", flex: "1 1 0", minHeight: 0, background: "var(--df-surface)" } },
      h(
        "div",
        {
          role: "tablist",
          "aria-label": t("terminal.tabs"),
          style: { display: "flex", alignItems: "center", gap: 2, height: 32, flexShrink: 0, padding: "0 4px", borderBottom: "1px solid var(--df-border)" },
        },
        tabs.map((tab, index) => {
          const info = terminals.find((terminal) => terminal.id === tab.focus);
          return info && h(TabButton, { key: tab.panes[0]?.id, info, panes: tab.panes.length, index, count: tabs.length, active: tab === front });
        }),
        h(ui["IconButton"], { size: "sm", label: t("terminal.new"), icon: icon(React, PLUS), onClick: () => void newTerminal() }),
        active !== null &&
          h(ui["IconButton"], { size: "sm", label: t("terminal.split"), icon: icon(React, SPLIT), onClick: () => void newTerminal(active) }),
        active !== null && h("span", { style: { flex: 1 } }),
        active !== null && h(ui["IconButton"], { size: "sm", label: t("terminal.previous"), icon: icon(React, UP), onClick: () => shells.get(active)?.go(-1) }),
        active !== null && h(ui["IconButton"], { size: "sm", label: t("terminal.next"), icon: icon(React, DOWN), onClick: () => shells.get(active)?.go(1) }),
      ),
      body,
    );
  };
}
