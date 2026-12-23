// The terminal panel: the user's shell in pseudo terminals run by this plugin's own process
// (backend/), drawn with xterm.js, in tabs.
//
// The host loads this file as a UI module: the default export gets the SDK and returns the
// component. Everything the panel needs is in this plugin; it styles itself with the host's
// components and design variables, and talks to its process through `sdk.backend`:
// calls `create`, `list`, `replay`, `write`, `resize`, `close`, and events `output`
// (`{id, offset, data}`, data in base64), `exit` (`{id, code}`) and `opened` (a terminal another
// plugin opened).

import { FitAddon } from "./vendor/addon-fit.mjs";
import { Terminal } from "./vendor/xterm.mjs";
import { terminalTheme } from "./theme.js";

/** @typedef {import("@devforge/plugin-ui").PluginUiSdk} PluginUiSdk */
/** @typedef {{ id: number, title: string, cwd: string, exitCode: number | null }} PtyInfo */
/** @typedef {{ id: number, offset: number, data: string }} Output */
/** @typedef {{ terminals: PtyInfo[], active: number | null, loaded: boolean }} State */

/** The window's terminals; kept while the panel is hidden, the shells keep running. */
const store = (() => {
  /** @type {State} */
  let state = { terminals: [], active: null, loaded: false };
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

  async function newTerminal() {
    try {
      const info = /** @type {PtyInfo} */ (await backend.call("create"));
      store.set((state) => ({ terminals: [...state.terminals, info], active: info.id }));
    } catch (reason) {
      report(reason);
    }
  }

  /** Shows the last of `terminals` that is not listed yet. @param {PtyInfo[]} terminals */
  function add(terminals) {
    store.set((state) => {
      const added = terminals.filter((info) => !state.terminals.some((known) => known.id === info.id));
      return { terminals: [...state.terminals, ...added], active: added.at(-1)?.id ?? state.active };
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
    store.set((state) => {
      const index = state.terminals.findIndex((info) => info.id === id);
      const terminals = state.terminals.filter((info) => info.id !== id);
      const next = terminals[Math.min(index, terminals.length - 1)];
      return { terminals, active: state.active === id ? (next?.id ?? null) : state.active };
    });
    // Already ended if it fails.
    backend.call("close", { id }).catch(() => {});
  }

  /** @param {number} id @param {number} exitCode */
  function markExited(id, exitCode) {
    store.set((state) => ({ terminals: state.terminals.map((info) => (info.id === id ? { ...info, exitCode } : info)) }));
  }

  /** One terminal: xterm.js showing the shell's output and sending what is typed. */
  function TerminalView(/** @type {{ info: PtyInfo, visible: boolean }} */ { info, visible }) {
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
      });
      const fit = new FitAddon();
      terminal.loadAddon(fit);
      terminal.open(parent);
      term.current = terminal;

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
        typing.dispose();
        terminal.dispose();
        term.current = null;
      };
      // One xterm.js per terminal; its output arrives through attach.
    }, [info.id]);

    React.useEffect(() => {
      if (!visible) return;
      fitNow.current();
      term.current?.focus();
    }, [visible]);

    return h("div", {
      ref: host,
      style: { flex: "1 1 0", minHeight: 0, minWidth: 0, overflow: "hidden", padding: "4px 0 4px 8px", display: visible ? "block" : "none" },
    });
  }

  /** A tab: the shell's name, a close button on hover. */
  function Tab(/** @type {{ info: PtyInfo, index: number, count: number, active: boolean }} */ { info, index, count, active }) {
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
        onClick: () => store.set({ active: info.id }),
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

    const { terminals, active, loaded } = state;
    let body;
    if (terminals.length > 0) {
      body = terminals.map((info) => h(TerminalView, { key: info.id, info, visible: info.id === active }));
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
        terminals.map((info, index) => h(Tab, { key: info.id, info, index, count: terminals.length, active: info.id === active })),
        h(ui["IconButton"], { size: "sm", label: t("terminal.new"), icon: icon(React, PLUS), onClick: () => void newTerminal() }),
      ),
      body,
    );
  };
}
