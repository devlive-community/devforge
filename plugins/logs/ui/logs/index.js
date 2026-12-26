// The Logs window: one log file, whatever its size, colored by level, filtered by level and
// text, and followed as it grows. Only the rows in sight are asked for. A UI module: the host
// passes its React and components; styling uses them and the design variables.
//
// It asks the plugin's code (backend/src/lib.rs): `open {path}`, `filter {least, text, regex,
// matchCase, line?}`, `rows {from, count}`, `close`; and hears the state on `changed`.

export default function define(sdk) {
  const { React, ui } = sdk;
  const h = React.createElement;
  const { useCallback, useEffect, useRef, useState } = React;

  const ROW = 18;
  const PAGE = 200;
  /** Browsers do not lay out boxes much higher than this; longer files are scaled into it. */
  const HIGHEST = 8_000_000;
  const LEVELS = ["none", "debug", "info", "warn", "error"];
  const COLORS = { error: "var(--df-danger)", warn: "var(--df-warning)", debug: "var(--df-fg-muted)", trace: "var(--df-fg-subtle)" };

  function failure(error) {
    const code = (error && error.code) || "unknown";
    const key = `error.${code}`;
    const text = sdk.t(key, (error && error.params) || {});
    return text === key ? sdk.t("error.unknown", { code }) : text;
  }

  /** A line with what it names (files, stack frames, addresses) to click on. */
  function Text({ text, folder }) {
    const [links, setLinks] = useState([]);
    useEffect(() => {
      let live = true;
      setLinks([]);
      sdk.linksIn(text, folder).then(
        (found) => live && setLinks(found),
        () => {},
      );
      return () => {
        live = false;
      };
    }, [text, folder]);
    const parts = [];
    let at = 0;
    for (const link of links) {
      if (link.start < at) continue;
      parts.push(text.slice(at, link.start));
      parts.push(
        h(
          "span",
          { key: link.start, role: "link", onClick: () => link.open(), style: { color: "var(--df-info)", textDecoration: "underline", cursor: "pointer" } },
          text.slice(link.start, link.end),
        ),
      );
      at = link.end;
    }
    parts.push(text.slice(at));
    return h(React.Fragment, null, ...parts);
  }

  return function LogsWindow() {
    const [state, setState] = useState(null);
    const [error, setError] = useState(null);
    const [opening, setOpening] = useState(false);
    const [least, setLeast] = useState("none");
    const [text, setText] = useState("");
    const [regex, setRegex] = useState(false);
    const [matchCase, setMatchCase] = useState(false);
    const [follow, setFollow] = useState(true);
    const [first, setFirst] = useState(0);
    const [height, setHeight] = useState(0);
    const [, redraw] = useState(0);
    const pages = useRef({ version: -1, rows: new Map(), asked: new Map() });
    const box = useRef(null);
    const watcher = useRef(null);
    const path = useRef(null);
    const filters = useRef({ least, text, regex, matchCase });
    filters.current = { least, text, regex, matchCase };

    const take = useCallback((next) => {
      if (next.path !== path.current) return;
      setState((now) => (now && now.path === next.path && now.version > next.version ? now : next));
    }, []);
    useEffect(() => sdk.backend.on("changed", take), [take]);
    useEffect(() => () => void sdk.backend.call("close").catch(() => {}), []);

    const open = useCallback((wanted) => {
      path.current = wanted;
      pages.current = { version: -1, rows: new Map(), asked: new Map() };
      setOpening(true);
      setError(null);
      setState(null);
      setFollow(true);
      setFirst(0);
      sdk.backend
        .call("open", { path: wanted })
        .then((opened) => {
          const now = filters.current;
          if (path.current !== wanted) return undefined;
          if (now.least === "none" && !now.text) return setState(opened);
          return sdk.backend.call("filter", now).then((answer) => path.current === wanted && setState(answer.state));
        })
        .catch((failed) => path.current === wanted && setError(failure(failed)))
        .finally(() => path.current === wanted && setOpening(false));
    }, []);

    useEffect(
      () =>
        sdk.onCommand("org.devlive.devforge.logs.viewer.open", (args) => {
          const wanted = (args && (args.path || (args.item && args.item.path))) || sdk.activeFile();
          if (wanted) open(wanted);
        }),
      [open],
    );

    // What is typed is looked for a moment later; the line at the top stays in sight.
    const asked = useRef(null);
    const filterKey = JSON.stringify([least, text, regex, matchCase]);
    useEffect(() => {
      if (asked.current === null || !path.current) {
        asked.current = filterKey;
        return undefined;
      }
      if (asked.current === filterKey) return undefined;
      const wanted = path.current;
      let live = true;
      const wait = setTimeout(() => {
        asked.current = filterKey;
        const top = rowAt(firstNow.current);
        sdk.backend.call("filter", { ...filters.current, line: top ? top.line : undefined }).then(
          (answer) => {
            if (!live || path.current !== wanted) return;
            setError(null);
            take(answer.state);
            if (!followNow.current && answer.place !== null) scrollTo(answer.place, answer.state.shown);
          },
          (failed) => live && path.current === wanted && setError(failure(failed)),
        );
      }, 200);
      return () => {
        live = false;
        clearTimeout(wait);
      };
    }, [filterKey, take]);

    const count = state ? state.shown : 0;
    const visible = Math.max(1, Math.ceil(height / ROW));
    const last = Math.max(0, count - Math.floor(height / ROW));
    const full = Math.min(count * ROW, HIGHEST);
    const firstNow = useRef(0);
    const followNow = useRef(true);
    firstNow.current = Math.min(first, last);
    followNow.current = follow;

    const rowAt = (index) => {
      const page = pages.current.rows.get(Math.floor(index / PAGE));
      return page && page[index % PAGE];
    };

    const scrollTo = (index, among) => {
      const element = box.current;
      if (!element) return;
      const end = Math.max(0, among - Math.floor(element.clientHeight / ROW));
      const to = Math.max(0, Math.min(end, index));
      setFirst(to);
      const room = Math.min(among * ROW, HIGHEST) - element.clientHeight;
      element.scrollTop = end > 0 ? (to / end) * Math.max(0, room) : 0;
    };

    const attach = useCallback((element) => {
      box.current = element;
      if (watcher.current) watcher.current.disconnect();
      watcher.current = null;
      if (!element) return;
      watcher.current = new ResizeObserver(() => setHeight(element.clientHeight));
      watcher.current.observe(element);
      setHeight(element.clientHeight);
    }, []);

    // At the end while following.
    useEffect(() => {
      if (!follow || !box.current) return;
      setFirst(last);
      box.current.scrollTop = box.current.scrollHeight;
    }, [follow, last, full]);

    // The pages in sight. One that was not full is asked for again once there is more.
    const version = state ? state.version : -1;
    const start = Math.min(first, last);
    useEffect(() => {
      if (version < 0 || !height) return;
      const held = pages.current;
      if (held.version !== version) {
        held.version = version;
        held.rows = new Map();
        held.asked = new Map();
      }
      const wanted = path.current;
      for (let page = Math.floor(start / PAGE); page * PAGE < Math.min(count, start + visible + 1); page += 1) {
        const size = Math.min(PAGE, count - page * PAGE);
        if ((held.asked.get(page) || 0) >= size) continue;
        held.asked.set(page, size);
        sdk.backend.call("rows", { from: page * PAGE, count: PAGE }).then(
          (answer) => {
            if (path.current !== wanted || held !== pages.current || held.version !== answer.version) return;
            const before = held.rows.get(page);
            if (!before || before.length <= answer.rows.length) held.rows.set(page, answer.rows);
            // Far pages are let go of.
            if (held.rows.size > 40) {
              for (const key of held.rows.keys()) {
                if (Math.abs(key - page) > 10) {
                  held.rows.delete(key);
                  held.asked.delete(key);
                }
              }
            }
            redraw((n) => n + 1);
          },
          (failed) => {
            held.asked.delete(page);
            if (path.current === wanted && held === pages.current) setError(failure(failed));
          },
        );
      }
    }, [version, start, count, visible, height]);

    const onScroll = () => {
      const element = box.current;
      const room = element.scrollHeight - element.clientHeight;
      if (room <= 0) return;
      const atEnd = element.scrollTop >= room - 2;
      if (!atEnd && followNow.current && element.scrollTop < room - ROW) setFollow(false);
      if (full < HIGHEST) setFirst(Math.floor(element.scrollTop / ROW));
      else setFirst(Math.round((element.scrollTop / room) * last));
    };
    // In a scaled file the wheel still moves by lines.
    const onWheel = (event) => {
      if (full < HIGHEST || !event.deltaY) return;
      setFollow(false);
      const lines = Math.trunc(event.deltaY / ROW) || Math.sign(event.deltaY);
      scrollTo(start + lines, count);
    };
    const onKeyDown = (event) => {
      const steps = { ArrowUp: -1, ArrowDown: 1, PageUp: 1 - visible, PageDown: visible - 1, Home: -count, End: count };
      const step = steps[event.key];
      if (step === undefined) return;
      event.preventDefault();
      setFollow(event.key === "End");
      scrollTo(start + step, count);
    };

    const folder = state ? state.path.replace(/[\\/][^\\/]*$/, "") : undefined;
    const digits = String(state ? state.lines : 0).length;
    const rows = [];
    for (let index = start; index < Math.min(count, start + visible + 1); index += 1) {
      const row = rowAt(index);
      rows.push(
        h(
          "div",
          { key: index, "data-level": row ? row.level : undefined, style: { height: ROW, lineHeight: `${ROW}px`, whiteSpace: "pre", color: (row && COLORS[row.level]) || "var(--df-fg)" } },
          h("span", { style: { display: "inline-block", width: `${digits + 1}ch`, marginRight: 12, textAlign: "right", color: "var(--df-fg-subtle)", userSelect: "none" } }, row ? row.line + 1 : ""),
          row ? h(Text, { text: row.text, folder }) : null,
          row && row.cut ? h("span", { style: { color: "var(--df-fg-subtle)" } }, ` ${sdk.t("logs.cut")}`) : null,
        ),
      );
    }

    const choose = () =>
      sdk.pickFile().then(
        (chosen) => chosen && open(chosen),
        (failed) => setError(failure(failed)),
      );

    const problem = error || (state && state.error ? failure(state.error) : null);
    const reading = state && !state.done && !state.error;
    const toolbar = h(
      "div",
      { style: { display: "flex", flexWrap: "wrap", alignItems: "center", gap: 8, padding: "4px 8px", borderBottom: "1px solid var(--df-border)", flexShrink: 0 } },
      h(ui.Button, { size: "sm", variant: "ghost", onClick: choose }, sdk.t("logs.open")),
      h("div", { style: { width: 150 } }, h(ui.Select, { size: "sm", value: least, onValueChange: setLeast, "aria-label": sdk.t("logs.level"), options: LEVELS.map((value) => ({ value, label: sdk.t(`logs.level.${value}`) })) })),
      h("div", { style: { width: 220 } }, h(ui.Input, { size: "sm", type: "search", value: text, onValueChange: setText, placeholder: sdk.t("logs.filter"), "aria-label": sdk.t("logs.filter") })),
      h(ui.Checkbox, { checked: regex, onCheckedChange: setRegex, label: sdk.t("logs.regex") }),
      h(ui.Checkbox, { checked: matchCase, onCheckedChange: setMatchCase, label: sdk.t("logs.matchCase") }),
      h(ui.Switch, { size: "sm", checked: follow, onCheckedChange: setFollow, label: sdk.t("logs.follow") }),
      state
        ? h(
            "span",
            { title: state.path, role: "status", style: { marginLeft: "auto", fontSize: 12, color: "var(--df-fg-muted)", whiteSpace: "nowrap", overflow: "hidden", textOverflow: "ellipsis" } },
            reading
              ? sdk.t("logs.reading", { name: state.name, percent: state.size ? Math.min(100, Math.floor((state.read / state.size) * 100)) : 0 })
              : sdk.t("logs.lines", { name: state.name, shown: state.shown, lines: state.lines }),
          )
        : null,
    );

    let body;
    if (opening) body = h("div", { style: { display: "flex", flex: 1, alignItems: "center", justifyContent: "center" } }, h(ui.Spinner, null));
    else if (!state) body = h(ui.Empty, { title: sdk.t(problem ? "logs.failed" : "logs.none.title"), description: problem || sdk.t("logs.none.description"), action: h(ui.Button, { size: "sm", onClick: choose }, sdk.t("logs.open")) });
    else if (count === 0 && !reading) body = h("div", { style: { padding: 12, fontSize: 13, color: "var(--df-fg-subtle)" } }, sdk.t(state.lines ? "logs.nothing" : "logs.empty"));
    else
      body = h(
        "div",
        { ref: attach, tabIndex: 0, role: "log", "aria-live": "off", "aria-label": sdk.t("toolwindow.viewer"), onScroll, onWheel, onKeyDown, style: { flex: 1, minHeight: 0, overflow: "auto", outline: "none", overflowAnchor: "none", fontFamily: "var(--font-mono)", fontSize: 12 } },
        h(
          "div",
          { style: { height: full, minWidth: "max-content" } },
          h("div", { style: { position: "sticky", top: 0, height: 0, overflow: "visible", padding: "0 8px" } }, rows),
        ),
      );

    return h(
      "div",
      { style: { display: "flex", flexDirection: "column", height: "100%", minHeight: 0 } },
      toolbar,
      problem && state ? h("div", { role: "alert", style: { padding: "4px 8px", fontSize: 12, color: "var(--df-danger)", flexShrink: 0 } }, problem) : null,
      body,
    );
  };
}
