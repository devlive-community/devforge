// The Scripts window: what the project's makefiles, justfiles and package.json files offer to
// run, by file. A double click or Enter runs one in the run console; one that needs arguments
// asks for them first. A UI module: the host passes its React and components; styling uses them
// and the design variables.
//
// It asks the plugin's code (backend/src/lib.rs): `view`, `run {path, name, arguments?}`; and
// hears `changed` when one of the files was saved.

import { rowsOf, split } from "./rows.js";

export default function define(sdk) {
  const { React, ui } = sdk;
  const h = React.createElement;
  const { useCallback, useEffect, useMemo, useRef, useState } = React;
  const ROW = 24;

  function failure(error) {
    const code = (error && error.code) || "unknown";
    const key = `error.${code}`;
    const text = sdk.t(key, (error && error.params) || {});
    return text === key ? sdk.t("error.unknown", { code }) : text;
  }

  function Sign({ path, size = 12, turned = false }) {
    return h(
      "svg",
      { width: size, height: size, viewBox: "0 0 12 12", "aria-hidden": true, style: { flexShrink: 0, transform: turned ? "rotate(90deg)" : "none", transition: "transform 120ms" } },
      h("path", { d: path, fill: "none", stroke: "currentColor", strokeWidth: 1.4, strokeLinecap: "round", strokeLinejoin: "round" }),
    );
  }

  const small = {
    display: "inline-grid",
    placeItems: "center",
    width: 20,
    height: 20,
    flexShrink: 0,
    border: 0,
    borderRadius: 4,
    background: "transparent",
    color: "inherit",
    cursor: "default",
  };

  function Row({ row, active, onPick, onToggle, onRun, onOpen }) {
    const entry = row.entry;
    const about = entry && (entry.about || entry.command);
    return h(
      "div",
      {
        id: `scripts-row-${row.id}`,
        role: "treeitem",
        "aria-level": entry ? 2 : 1,
        "aria-expanded": entry ? undefined : row.open,
        "aria-selected": active,
        title: entry ? [entry.name, entry.about, entry.command].filter(Boolean).join("\n") : row.file.path,
        onMouseDown: () => onPick(row),
        onClick: () => (entry ? undefined : onToggle(row)),
        onDoubleClick: () => (entry && !row.file.unavailable ? onRun(row) : undefined),
        style: {
          display: "flex",
          alignItems: "center",
          gap: 6,
          height: ROW,
          padding: `0 6px 0 ${entry ? 24 : 8}px`,
          fontSize: 13,
          cursor: "default",
          whiteSpace: "nowrap",
          background: active ? "var(--df-active)" : "transparent",
          color: row.file.unavailable && entry ? "var(--df-fg-subtle)" : "var(--df-fg)",
        },
      },
      entry ? null : h("span", { style: { display: "inline-flex", color: "var(--df-fg-muted)" } }, h(Sign, { path: "M4.5 2.5 8 6l-3.5 3.5", turned: row.open })),
      h("span", { style: { flexShrink: 0, maxWidth: "70%", overflow: "hidden", textOverflow: "ellipsis", fontWeight: entry ? 400 : 500 } }, entry ? entry.name : row.file.file),
      entry
        ? entry.parameters.map((p) =>
            h("span", { key: p.name, style: { flexShrink: 0, fontSize: 12, color: "var(--df-fg-muted)" } }, p.required ? p.name : `[${p.name}]`),
          )
        : null,
      h(
        "span",
        { style: { flex: 1, minWidth: 0, overflow: "hidden", textOverflow: "ellipsis", fontSize: 12, color: "var(--df-fg-subtle)", fontFamily: entry && !entry.about ? "var(--font-mono)" : undefined } },
        about || "",
      ),
      active
        ? h(
            "button",
            { type: "button", tabIndex: -1, "aria-label": sdk.t("scripts.source"), title: sdk.t("scripts.source"), style: small, onClick: (event) => (event.stopPropagation(), onOpen(row)) },
            h(Sign, { path: "M7 1.5H3v9h6v-7zM7 1.5v2h2" }),
          )
        : null,
      active && entry && !row.file.unavailable
        ? h(
            "button",
            { type: "button", tabIndex: -1, "aria-label": sdk.t("scripts.run", { name: entry.name }), title: sdk.t("scripts.run", { name: entry.name }), style: { ...small, color: "var(--df-success)" }, onClick: () => onRun(row) },
            h(Sign, { path: "M3.5 2 9.5 6l-6 4z" }),
          )
        : null,
    );
  }

  /** Asks for what a recipe takes. */
  function Arguments({ row, onClose, onRun }) {
    const [text, setText] = useState("");
    const { name, parameters } = row.entry;
    const values = split(text);
    const enough = values !== null && values.length >= parameters.filter((p) => p.required).length;
    const go = () => enough && onRun(row, values);
    return h(
      ui.Modal,
      {
        open: true,
        onOpenChange: (open) => !open && onClose(),
        title: sdk.t("scripts.arguments.title", { name }),
        closeLabel: sdk.t("scripts.close"),
        footer: h(
          React.Fragment,
          null,
          h(ui.Button, { variant: "secondary", onClick: onClose }, sdk.t("scripts.cancel")),
          h(ui.Button, { disabled: !enough, onClick: go }, sdk.t("scripts.runNow")),
        ),
      },
      h("p", { style: { margin: "0 0 8px", fontSize: 13, color: "var(--df-fg-muted)" } }, sdk.t("scripts.arguments.takes", { names: parameters.map((p) => (p.required ? p.name : `[${p.name}]`)).join(" ") })),
      h(ui.Input, {
        autoFocus: true,
        "aria-label": sdk.t("scripts.arguments.label"),
        placeholder: sdk.t("scripts.arguments.hint"),
        value: text,
        onChange: (event) => setText(event.target.value),
        onKeyDown: (event) => event.key === "Enter" && go(),
      }),
    );
  }

  return function ScriptsWindow() {
    const [view, setView] = useState(null);
    const [error, setError] = useState(null);
    const [closed, setClosed] = useState(() => new Set());
    const [filter, setFilter] = useState("");
    const [activeId, setActiveId] = useState(null);
    const [asking, setAsking] = useState(null);
    const [loading, setLoading] = useState(false);
    const box = useRef(null);
    const asked = useRef(0);

    const load = useCallback(() => {
      const mine = ++asked.current;
      setLoading(true);
      sdk.backend.call("view").then(
        (next) => {
          if (mine !== asked.current) return;
          setView(next);
          setError(null);
          setLoading(false);
        },
        (failed) => {
          if (mine !== asked.current) return;
          setError(failure(failed));
          setLoading(false);
        },
      );
    }, []);
    useEffect(() => {
      load();
      return sdk.backend.on("changed", load);
    }, [load]);

    const rows = useMemo(() => (view ? rowsOf(view.files, closed, filter) : []), [view, closed, filter]);
    const at = rows.findIndex((row) => row.id === activeId);
    useEffect(() => {
      if (at < 0 || !box.current) return;
      const top = at * ROW;
      if (top < box.current.scrollTop) box.current.scrollTop = top;
      else if (top + ROW > box.current.scrollTop + box.current.clientHeight) box.current.scrollTop = top + ROW - box.current.clientHeight;
    }, [at]);

    const toggle = (row) =>
      setClosed((current) => {
        const next = new Set(current);
        if (!next.delete(row.id)) next.add(row.id);
        return next;
      });
    const start = (row, values) => {
      setAsking(null);
      sdk.backend.call("run", { path: row.file.path, name: row.entry.name, arguments: values }).then(
        () => setError(null),
        (failed) => setError(failure(failed)),
      );
    };
    const run = (row) => (row.entry.parameters.some((p) => p.required) ? setAsking(row) : start(row, []));
    const openSource = (row) => sdk.openFile(row.file.path, row.entry ? { line: row.entry.line, from: 0, to: 0 } : undefined);

    const onKeyDown = (event) => {
      if (rows.length === 0) return;
      const row = rows[Math.max(at, 0)];
      const move = (to) => setActiveId(rows[Math.max(0, Math.min(rows.length - 1, to))].id);
      if (event.key === "ArrowDown") move(at + 1);
      else if (event.key === "ArrowUp") move(at - 1);
      else if (event.key === "Home") move(0);
      else if (event.key === "End") move(rows.length - 1);
      else if (event.key === "ArrowRight" && !row.entry && !row.open) toggle(row);
      else if (event.key === "ArrowLeft" && !row.entry && row.open) toggle(row);
      else if (event.key === "ArrowLeft" && row.entry) setActiveId(row.file.path);
      else if (event.key === "Enter" && row.entry) !row.file.unavailable && run(row);
      else if (event.key === "Enter") toggle(row);
      else return;
      event.preventDefault();
    };

    let body;
    if (!view && error) {
      body = h(ui.Empty, { title: sdk.t("scripts.failed"), description: error, action: h(ui.Button, { size: "sm", onClick: load }, sdk.t("scripts.refresh")) });
    } else if (!view) {
      body = h("div", { style: { display: "grid", flex: 1, placeItems: "center" } }, h(ui.Spinner, null));
    } else if (view.files.length === 0) {
      body = h(ui.Empty, { title: sdk.t("scripts.none.title"), description: sdk.t("scripts.none.description") });
    } else if (rows.length === 0) {
      body = h(ui.Empty, { title: sdk.t("scripts.nothing") });
    } else {
      body = h(
        "div",
        {
          ref: box,
          role: "tree",
          tabIndex: 0,
          "aria-label": sdk.t("toolwindow.scripts"),
          "aria-activedescendant": at >= 0 ? `scripts-row-${rows[at].id}` : undefined,
          onKeyDown,
          style: { flex: 1, minHeight: 0, overflow: "auto", outline: "none", padding: "4px 0" },
        },
        rows.map((row) => h(Row, { key: row.id, row, active: row.id === activeId, onPick: (one) => setActiveId(one.id), onToggle: toggle, onRun: run, onOpen: openSource })),
      );
    }
    return h(
      "div",
      { style: { display: "flex", flexDirection: "column", flex: 1, minHeight: 0, height: "100%" } },
      h(
        "div",
        { style: { display: "flex", alignItems: "center", gap: 6, padding: "4px 8px", borderBottom: "1px solid var(--df-border)", flexShrink: 0 } },
        h(ui.Input, { size: "sm", type: "search", "aria-label": sdk.t("scripts.filter"), placeholder: sdk.t("scripts.filter"), value: filter, onChange: (event) => setFilter(event.target.value) }),
        h(ui.Button, { size: "sm", variant: "ghost", disabled: loading, onClick: load }, sdk.t("scripts.refresh")),
      ),
      error && view ? h(ui.Banner, { tone: "danger" }, error) : null,
      view && view.files.some((file) => file.unavailable) ? h(ui.Banner, { tone: "info" }, sdk.t("scripts.unavailable")) : null,
      body,
      view && view.more > 0 ? h("div", { style: { padding: "4px 8px", fontSize: 12, color: "var(--df-fg-subtle)" } }, sdk.t("scripts.more", { count: view.more })) : null,
      asking ? h(Arguments, { row: asking, onClose: () => setAsking(null), onRun: start }) : null,
    );
  };
}
