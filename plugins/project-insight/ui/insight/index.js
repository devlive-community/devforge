// The Project Analysis window: lines of code, licences of the dependencies, and packages that use
// each other. A UI module: the host passes its React and components; styling uses them and the
// design variables.
//
// It asks the plugin's code (backend/src/lib.rs): `lines {folder, again}`, `licences`, `export
// {to}`, `packages {tests}` and `places {from, to, tests}`.

import { cyclesOf, licenceGroups, packageGroups } from "./rows.js";

export default function define(sdk) {
  const { React, ui } = sdk;
  const h = React.createElement;
  const { useCallback, useEffect, useMemo, useRef, useState } = React;

  const line = "1px solid var(--df-border)";
  const muted = { color: "var(--df-fg-muted)", fontSize: 12 };
  const column = { display: "flex", flexDirection: "column", flex: 1, minHeight: 0 };
  const bar = { display: "flex", alignItems: "center", gap: 8, padding: "4px 8px", borderBottom: line, flexShrink: 0 };
  const cut = { overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" };

  function failure(error) {
    const code = (error && error.code) || "unknown";
    const key = `error.${code}`;
    const text = sdk.t(key, (error && error.params) || {});
    return text === key ? sdk.t("error.unknown", { code }) : text;
  }

  /** The answer to `method`; `ask(params)` asks again, and an answer to an older one is dropped. */
  function useAnswer(method, first) {
    const [state, setState] = useState({ answer: null, error: null, since: Date.now() });
    const turn = useRef(0);
    const ask = useCallback((params) => {
      const mine = ++turn.current;
      setState((now) => ({ ...now, since: Date.now() }));
      sdk.backend.call(method, params).then(
        (answer) => mine === turn.current && setState({ answer, error: null, since: null }),
        (failed) => mine === turn.current && setState((now) => ({ answer: now.answer, error: failure(failed), since: null })),
      );
    }, []);
    useEffect(() => {
      ask(first);
      return () => void ++turn.current;
    }, []);
    return [state, ask];
  }

  /** That it is being worked on, and for how long. */
  function Working({ since }) {
    const [now, setNow] = useState(Date.now());
    useEffect(() => {
      const clock = setInterval(() => setNow(Date.now()), 500);
      return () => clearInterval(clock);
    }, []);
    const seconds = Math.max(0, Math.floor((now - since) / 1000));
    return h("div", { style: { ...muted, display: "flex", flex: 1, alignItems: "center", justifyContent: "center", gap: 8 } }, h(ui.Spinner, null), sdk.t("insight.working", { seconds }));
  }

  /** What a page shows while it has nothing yet, or why it has nothing. */
  const waiting = (state, again) =>
    state.error
      ? h(ui.Empty, { title: sdk.t("insight.failed"), description: state.error, action: h(ui.Button, { size: "sm", onClick: again }, sdk.t("insight.refresh")) })
      : h(Working, { since: state.since || Date.now() });

  const refresh = (state, again) => h(ui.Button, { size: "sm", variant: "ghost", disabled: state.since !== null, onClick: again }, sdk.t("insight.refresh"));

  const number = (n) => n.toLocaleString();

  function Counts({ label, rows, onOpen }) {
    const cell = { padding: "3px 8px", textAlign: "right", fontVariantNumeric: "tabular-nums" };
    const columns = ["files", "code", "comments", "blank"];
    return h(
      "table",
      { "aria-label": label, style: { width: "100%", borderCollapse: "collapse", fontSize: 12, marginBottom: 12 } },
      h("thead", null, h("tr", { style: { color: "var(--df-fg-muted)", borderBottom: line } }, h("th", { style: { ...cell, textAlign: "left", fontWeight: 500 } }, label), columns.map((id) => h("th", { key: id, style: { ...cell, fontWeight: 500, whiteSpace: "nowrap" } }, sdk.t(`lines.${id}`))))),
      h(
        "tbody",
        null,
        rows.map((row) =>
          h(
            "tr",
            { key: row.id, style: { borderBottom: line, fontWeight: row.id === "" ? 600 : 400 } },
            h(
              "td",
              { style: { ...cell, textAlign: "left", wordBreak: "break-word" } },
              onOpen
                ? h("button", { type: "button", onClick: () => onOpen(row.name), style: { border: 0, padding: 0, background: "transparent", color: "var(--df-primary)", font: "inherit", textAlign: "left", cursor: "default" } }, row.name)
                : row.name,
            ),
            columns.map((id) => h("td", { key: id, style: cell }, number(row[id]))),
          ),
        ),
      ),
    );
  }

  function Lines() {
    const [folder, setFolder] = useState([]);
    const [state, ask] = useAnswer("lines", { folder: "", again: true });
    const go = (to, again = false) => {
      setFolder(to);
      ask({ folder: to.join("/"), again });
    };
    const again = () => go(folder, true);
    const { answer } = state;
    if (!answer) return waiting(state, again);
    const named = (rows) => rows.map((row) => ({ ...row, id: row.name }));
    return h(
      "div",
      { style: column },
      h(
        "div",
        { style: bar },
        h(ui.Button, { size: "sm", variant: "ghost", disabled: folder.length === 0, onClick: () => go(folder.slice(0, -1)) }, sdk.t("lines.up")),
        h("span", { style: { ...muted, ...cut, flex: 1, minWidth: 0 }, title: folder.join("/") }, folder.length > 0 ? folder.join("/") : sdk.t("lines.project")),
        refresh(state, again),
      ),
      state.error ? h(ui.Banner, { tone: "danger" }, state.error) : null,
      answer.more ? h(ui.Banner, { tone: "warning" }, sdk.t("lines.more")) : null,
      answer.total.files === 0
        ? h(ui.Empty, { title: sdk.t("lines.none") })
        : h(
            "div",
            { style: { flex: 1, minHeight: 0, overflow: "auto", padding: "4px 0" } },
            h(Counts, { label: sdk.t("lines.languages"), rows: [...named(answer.languages), { ...answer.total, id: "", name: sdk.t("lines.total") }] }),
            answer.folders.length > 0 ? h(Counts, { label: sdk.t("lines.folders"), rows: named(answer.folders), onOpen: (name) => go([...folder, name]) }) : null,
          ),
    );
  }

  /**
   * Rows that open, of `{id, level, text, detail, title, bold, children?, onOpen?}`; those without
   * children open something with Enter or a double click.
   */
  function Tree({ label, rows, open, onToggle }) {
    const [activeId, setActiveId] = useState(null);
    const box = useRef(null);
    const at = rows.findIndex((row) => row.id === activeId);
    const use = (row) => (row.children ? onToggle(row) : row.onOpen && row.onOpen());
    const onKeyDown = (event) => {
      if (rows.length === 0) return;
      const row = rows[Math.max(at, 0)];
      const move = (to) => {
        const next = Math.max(0, Math.min(rows.length - 1, to));
        setActiveId(rows[next].id);
        const shown = box.current && box.current.children[next];
        if (shown) shown.scrollIntoView({ block: "nearest" });
      };
      if (event.key === "ArrowDown") move(at + 1);
      else if (event.key === "ArrowUp") move(at - 1);
      else if (event.key === "Home") move(0);
      else if (event.key === "End") move(rows.length - 1);
      else if (event.key === "ArrowRight" && row.children && !open.has(row.id)) onToggle(row);
      else if (event.key === "ArrowLeft" && row.children && open.has(row.id)) onToggle(row);
      else if (event.key === "ArrowLeft") move(rows.slice(0, Math.max(at, 0)).findLastIndex((above) => above.level < row.level));
      else if (event.key === "Enter") use(row);
      else return;
      event.preventDefault();
    };
    return h(
      "div",
      { ref: box, role: "tree", tabIndex: 0, "aria-label": label, onKeyDown, style: { flex: 1, minHeight: 0, overflow: "auto", outline: "none", padding: "4px 0" } },
      rows.map((row) =>
        h(
          "div",
          {
            key: row.id,
            role: "treeitem",
            "aria-level": row.level,
            "aria-expanded": row.children ? open.has(row.id) : undefined,
            "aria-selected": row.id === activeId,
            title: row.title || row.text,
            onMouseDown: () => setActiveId(row.id),
            onClick: () => row.children && onToggle(row),
            onDoubleClick: () => !row.children && use(row),
            style: { display: "flex", alignItems: "center", gap: 6, height: 24, padding: `0 8px 0 ${8 + (row.level - 1) * 16}px`, fontSize: 13, cursor: "default", background: row.id === activeId ? "var(--df-active)" : "transparent" },
          },
          h(
            "svg",
            { width: 12, height: 12, viewBox: "0 0 12 12", "aria-hidden": true, style: { flexShrink: 0, color: "var(--df-fg-muted)", visibility: row.children ? "visible" : "hidden", transform: open.has(row.id) ? "rotate(90deg)" : "none" } },
            h("path", { d: "M4.5 2.5 8 6l-3.5 3.5", fill: "none", stroke: "currentColor", strokeWidth: 1.4, strokeLinecap: "round", strokeLinejoin: "round" }),
          ),
          h("span", { style: { ...cut, minWidth: 0, fontWeight: row.bold ? 500 : 400 } }, row.text),
          h("span", { style: { ...muted, marginLeft: "auto", flexShrink: 0, whiteSpace: "nowrap" } }, row.detail),
        ),
      ),
    );
  }

  /** The rows of `roots` that show with `open` ones opened. */
  const shownOf = (roots, open) => roots.flatMap((row) => [row, ...(row.children && open.has(row.id) ? shownOf(row.children, open) : [])]);

  function useOpen() {
    const [open, setOpen] = useState(() => new Set());
    const toggle = (row) =>
      setOpen((now) => {
        const next = new Set(now);
        if (!next.delete(row.id)) next.add(row.id);
        return next;
      });
    return [open, toggle];
  }

  function Licences() {
    const [state, ask] = useAnswer("licences", {});
    const [filter, setFilter] = useState("");
    const [open, toggle] = useOpen();
    const [saving, setSaving] = useState(false);
    const again = () => ask({});
    const items = state.answer ? state.answer.items : [];
    const roots = useMemo(() => licenceGroups(items, filter, sdk.t, (file) => sdk.openFile(file)), [items, filter]);
    if (!state.answer) return waiting(state, again);
    const save = async () => {
      setSaving(true);
      try {
        const to = await sdk.saveFile("licenses.csv");
        if (to === null) return;
        await sdk.backend.call("export", { to });
        ui.toast({ tone: "success", title: sdk.t("licences.saved") });
      } catch (failed) {
        ui.toast({ tone: "danger", title: failure(failed) });
      } finally {
        setSaving(false);
      }
    };
    return h(
      "div",
      { style: column },
      h(
        "div",
        { style: bar },
        h(ui.Input, { size: "sm", type: "search", value: filter, onValueChange: setFilter, placeholder: sdk.t("licences.filter"), "aria-label": sdk.t("licences.filter") }),
        h(ui.Button, { size: "sm", variant: "ghost", loading: saving, disabled: saving || items.length === 0, onClick: () => void save() }, sdk.t("licences.export")),
        refresh(state, again),
      ),
      state.error ? h(ui.Banner, { tone: "danger" }, state.error) : null,
      items.length === 0
        ? h(ui.Empty, { title: sdk.t("licences.none"), description: sdk.t("licences.none.hint") })
        : h(Tree, { label: sdk.t("licences.tab"), rows: shownOf(roots, filter ? new Set([...open, ...roots.map((row) => row.id)]) : open), open: filter ? new Set([...open, ...roots.map((row) => row.id)]) : open, onToggle: toggle }),
      h("div", { style: { ...muted, padding: "4px 8px", borderTop: line } }, sdk.t("licences.about", { count: items.length })),
    );
  }

  function Packages() {
    const [tests, setTests] = useState(false);
    const [state, ask] = useAnswer("packages", { tests: false });
    const [open, toggle] = useOpen();
    // The lines of each use that was opened.
    const [places, setPlaces] = useState({});
    const again = (withTests = tests) => {
      setPlaces({});
      ask({ tests: withTests });
    };
    const { answer } = state;
    const use = (from, to) => {
      const key = `${from}>${to}`;
      return places[key] || null;
    };
    const load = (from, to) => {
      const key = `${from}>${to}`;
      if (places[key]) return;
      sdk.backend.call("places", { from, to, tests }).then(
        (found) => setPlaces((now) => ({ ...now, [key]: found.places })),
        (failed) => ui.toast({ tone: "danger", title: failure(failed) }),
      );
    };
    const show = (place) => sdk.openFile(place.path, { line: place.line, from: 0, to: 0 });
    const roots = answer ? [...cyclesOf(answer, sdk.t, use, show), ...packageGroups(answer, sdk.t, use, show)] : [];
    // What was open stays so, and its lines are asked for again.
    const rows = shownOf(roots, open);
    useEffect(() => rows.filter((row) => row.use && open.has(row.id)).forEach((row) => load(...row.use)));
    if (!answer) return waiting(state, () => again());
    return h(
      "div",
      { style: column },
      h(
        "div",
        { style: bar },
        h("div", { style: { flex: 1 } }, h(ui.Checkbox, { checked: tests, onCheckedChange: (on) => (setTests(on), again(on)), label: sdk.t("packages.tests") })),
        refresh(state, () => again()),
      ),
      state.error ? h(ui.Banner, { tone: "danger" }, state.error) : null,
      answer.packages.length === 0
        ? h(ui.Empty, { title: sdk.t("packages.none") })
        : h(
            React.Fragment,
            null,
            h("div", { style: { padding: 8, flexShrink: 0 } }, h(ui.Banner, { tone: answer.cycles.length > 0 ? "warning" : "success" }, sdk.t("packages.cycles", { count: answer.cycles.length }))),
            h(Tree, { label: sdk.t("packages.tab"), rows, open, onToggle: toggle }),
          ),
    );
  }

  const TABS = { lines: Lines, licences: Licences, packages: Packages };

  return function InsightWindow() {
    const [tab, setTab] = useState("lines");
    // A page is worked out when it is first looked at, and stays.
    const [seen, setSeen] = useState(["lines"]);
    const pick = (next) => {
      setTab(next);
      setSeen((now) => (now.includes(next) ? now : [...now, next]));
    };
    return h(
      "div",
      { style: { display: "flex", flexDirection: "column", height: "100%" } },
      h(ui.Tabs, { value: tab, onValueChange: pick, "aria-label": sdk.t("toolwindow.insight"), items: Object.keys(TABS).map((value) => ({ value, label: sdk.t(`${value}.tab`) })) }),
      seen.map((id) => h("div", { key: id, style: { ...column, display: tab === id ? "flex" : "none" } }, h(TABS[id]))),
    );
  };
}
