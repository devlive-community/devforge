// The Jupyter notebook editor: cells of code and Markdown, run in a kernel, with what they
// printed. A UI module: the host passes its React and components, and the file; styling uses
// them and the design variables.

import { codeName } from "./document.js";
import { markdown, named, script } from "./export.js";
import { outputs } from "./output.js";
import { sessionOf } from "./session.js";

export default function define(sdk) {
  const { React, ui } = sdk;
  const h = React.createElement;
  const { memo, useCallback, useEffect, useMemo, useReducer, useRef, useState } = React;
  const Output = outputs(sdk);
  const REFRESH = "\0refresh";

  const ICONS = {
    run: ["M7 5l11 7-11 7z"],
    all: ["M4 5l8 7-8 7z", "M13 5l8 7-8 7z"],
    stop: ["M6 6h12v12H6z"],
    restart: ["M4 12a8 8 0 1 0 2.5-5.8L4 8.5", "M4 4v4.5h4.5"],
    end: ["M12 3v9", "M6.5 7a8 8 0 1 0 11 0"],
    clear: ["M4 7h16", "M4 12h9", "M4 17h6", "M16 14l5 5", "M21 14l-5 5"],
    up: ["M12 19V5", "M6 11l6-6 6 6"],
    down: ["M12 5v14", "M6 13l6 6 6-6"],
    remove: ["M4 7h16", "M9 7V4h6v3", "M6 7l1 13h10l1-13"],
    add: ["M12 5v14", "M5 12h14"],
    problem: ["M12 4l9 16H3z", "M12 10v4", "M12 17v.01"],
    variables: ["M8 4c-3 0-3 2-3 4s0 4-2 4c2 0 2 2 2 4s0 4 3 4", "M16 4c3 0 3 2 3 4s0 4 2 4c-2 0-2 2-2 4s0 4-3 4", "M10 10l4 4", "M14 10l-4 4"],
    export: ["M12 15V4", "M8 8l4-4 4 4", "M5 13v6h14v-6"],
  };
  const icon = (name) =>
    h(
      "svg",
      { width: 14, height: 14, viewBox: "0 0 24 24", fill: "none", stroke: "currentColor", strokeWidth: 2, strokeLinecap: "round", strokeLinejoin: "round", "aria-hidden": true },
      ICONS[name].map((d) => h("path", { key: d, d })),
    );
  const act = (name, label, onClick, props = {}) => h(ui.IconButton, { size: "sm", icon: icon(name), label: sdk.t(label), onClick, ...props });

  function failure(error) {
    const code = (error && error.code) || "unknown";
    const key = `error.${code}`;
    const text = sdk.t(key, (error && error.params) || {});
    return text === key ? sdk.t("error.unknown", { code }) : text;
  }

  /** The line a program asks for with `input()`. */
  function Ask({ session, asks }) {
    const [text, setText] = useState("");
    const box = useRef(null);
    useEffect(() => box.current?.querySelector("input")?.focus(), []);
    return h(
      "form",
      {
        ref: box,
        onSubmit: (event) => {
          event.preventDefault();
          session.answer(text);
        },
        style: { display: "flex", gap: 8, alignItems: "center", padding: "4px 8px" },
      },
      asks.prompt && h("span", { style: { fontFamily: "var(--font-mono)", fontSize: 12, whiteSpace: "pre-wrap" } }, asks.prompt),
      h("div", { style: { flex: 1 } }, h(ui.Input, { size: "sm", type: asks.secret ? "password" : "text", value: text, onValueChange: setText, "aria-label": asks.prompt || sdk.t("cell.input") })),
      h(ui.Button, { size: "sm", type: "submit" }, sdk.t("cell.answer")),
    );
  }

  const LINE = { width: 1, height: 16, margin: "0 6px", background: "var(--df-border)" };
  const TYPES = ["code", "markdown", "raw"].map((value) => ({ value, label: sdk.t(`type.${value}`) }));

  const Cell = memo(function Cell({ session, cell, index, state, asks, selected, editing, language, readonly, found, target, onSelect, onRun, onEdit, onDefinition }) {
    const { key, type, source } = cell;
    const field = useRef(null);
    const box = useRef(null);
    const rendered = type === "markdown" && !editing;
    useEffect(() => {
      if (!selected) return;
      if (box.current && !box.current.contains(document.activeElement)) {
        if (rendered) box.current.focus({ preventScroll: true });
        else field.current?.focus();
      }
      box.current?.scrollIntoView({ block: "nearest" });
    }, [selected, rendered]);
    useEffect(() => {
      if (target) field.current?.select(target.from, target.to);
    }, [target]);
    const problems = useMemo(() => (found ?? []).map((one) => ({ from: one.from, to: one.to, severity: one.kind === "syntax" ? "error" : "warning", text: problemText(one) })), [found]);
    const complete = useCallback(
      (text, offset) => sdk.backend.call("complete", { path: session.path, text, offset }).catch(() => []),
      [session],
    );
    const keyDown = (event) => {
      if (event.key === "Enter" && (event.shiftKey || event.metaKey || event.ctrlKey) && !event.nativeEvent.isComposing) {
        event.preventDefault();
        event.stopPropagation();
        onRun(key, event.shiftKey);
      } else if (rendered && event.key === "Enter" && event.target === box.current && !readonly) {
        event.preventDefault();
        onEdit(key);
      } else if (type === "markdown" && editing && event.key === "Escape" && !event.defaultPrevented) {
        onEdit(null);
      }
    };
    const count = state ? "*" : (cell.count ?? " ");
    const label = sdk.t(`type.${type}.label`, { number: index + 1 });
    return h(
      "section",
      {
        ref: box,
        tabIndex: -1,
        "aria-label": label,
        "aria-busy": Boolean(state),
        onKeyDownCapture: keyDown,
        onFocus: () => onSelect(key),
        onMouseDown: () => onSelect(key),
        style: { display: "flex", outline: "none", padding: "4px 12px 4px 0", borderLeft: `3px solid ${selected ? "var(--df-primary)" : "transparent"}` },
      },
      h(
        "div",
        { style: { width: 60, flexShrink: 0, display: "flex", flexDirection: "column", alignItems: "center", gap: 2, paddingTop: 4, color: "var(--df-fg-subtle)", fontFamily: "var(--font-mono)", fontSize: 11 } },
        type === "code" && h("span", { title: state ? sdk.t(`cell.${state}`) : undefined }, `[${count}]`),
        type === "code" && !readonly && (state ? act("stop", "action.interrupt", () => void session.ask("interrupt")) : act("run", "cell.run", () => onRun(key, false))),
      ),
      h(
        "div",
        { style: { flex: 1, minWidth: 0 } },
        rendered
          ? h(
              "div",
              { onDoubleClick: () => !readonly && onEdit(key), style: { padding: "2px 8px", minHeight: 24, userSelect: "text" } },
              source.trim() ? h(ui.Markdown, { text: source }) : h("span", { style: { color: "var(--df-fg-subtle)", fontSize: 12 } }, sdk.t("cell.emptyText")),
            )
          : readonly
            ? h("pre", { style: { margin: 0, padding: 8, border: "1px solid var(--df-border)", borderRadius: 6, fontFamily: "var(--font-mono)", fontSize: 12, whiteSpace: "pre-wrap" } }, source)
            : h(ui.CodeField, {
                key: type,
                value: source,
                onValueChange: (text) => session.edit(key, text),
                "aria-label": label,
                language: type === "code" ? language : type === "markdown" ? "cell.md" : "cell.txt",
                field,
                ...(type === "code" ? { complete, triggers: ["."], problems, onDefinition: (offset) => onDefinition(key, offset) } : {}),
              }),
        type === "code" && cell.outputs.length > 0 && h("div", { role: "group", "aria-label": sdk.t("output.label", { number: index + 1 }), style: { paddingTop: 4 } }, cell.outputs.map((output, i) => h(Output, { key: i, output }))),
        asks && h(Ask, { session, asks }),
      ),
    );
  });

  const problemText = ({ kind, text }) => (kind === "undefined" ? sdk.t("problem.undefined", { name: text }) : sdk.t("problem.syntax", { reason: text }));

  function Export({ session }) {
    const [open, setOpen] = useState(false);
    const save = async (made) => {
      setOpen(false);
      const { end, text } = made;
      try {
        const to = await sdk.saveFile(named(session.path, end));
        if (!to) return;
        await sdk.backend.call("export", { path: session.path, to, text });
        ui.toast({ title: sdk.t("export.done", { path: to }), tone: "success" });
      } catch (error) {
        ui.toast({ title: failure(error), tone: "danger" });
      }
    };
    const choice = (label, make) => h(ui.Button, { size: "sm", variant: "ghost", style: { justifyContent: "flex-start" }, onClick: () => void save(make(session.notebook)) }, sdk.t(label));
    const content = h(
      "div",
      { style: { display: "flex", flexDirection: "column", padding: 4, minWidth: 180 } },
      choice("export.script", script),
      choice("export.markdown", (notebook) => markdown(notebook, sdk.t("output.picture"))),
    );
    return h(ui.Popover, { open, onOpenChange: setOpen, label: sdk.t("export.title"), content }, h(ui.IconButton, { size: "sm", icon: icon("export"), label: sdk.t("export.title") }));
  }

  const CELL = { padding: "4px 8px", textAlign: "left", overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap", borderBottom: "1px solid var(--df-border)" };

  function Variables({ session }) {
    useEffect(() => session.watchVariables(), [session]);
    const { variables: told } = session;
    const running = ["idle", "busy"].includes(session.kernel.state);
    const empty = !running ? "variables.notRunning" : told === undefined ? null : told === null ? "variables.unknown" : told.variables.length === 0 ? "variables.none" : null;
    const heads = ["name", "kind", "size", "value"];
    return h(
      "aside",
      { "aria-label": sdk.t("variables.title"), style: { width: "36%", minWidth: 260, maxWidth: 560, display: "flex", flexDirection: "column", borderLeft: "1px solid var(--df-border)", minHeight: 0 } },
      h("div", { style: { padding: "6px 8px", fontSize: 12, fontWeight: 600, borderBottom: "1px solid var(--df-border)" } }, sdk.t("variables.title")),
      empty
        ? h("div", { style: { padding: 12, fontSize: 12, color: "var(--df-fg-muted)" } }, sdk.t(empty))
        : h(
            "div",
            { style: { flex: 1, minHeight: 0, overflow: "auto" } },
            h(
              "table",
              { style: { width: "100%", tableLayout: "fixed", borderCollapse: "collapse", fontSize: 12 } },
              h("colgroup", null, ["26%", "20%", "16%", "38%"].map((width) => h("col", { key: width, style: { width } }))),
              h("thead", null, h("tr", null, heads.map((head) => h("th", { key: head, scope: "col", style: { ...CELL, color: "var(--df-fg-muted)", fontWeight: 500 } }, sdk.t(`variables.${head}`))))),
              h(
                "tbody",
                null,
                (told?.variables ?? []).map((one) => h("tr", { key: one.name }, heads.map((head) => h("td", { key: head, title: one[head], style: { ...CELL, fontFamily: "var(--font-mono)", userSelect: "text" } }, one[head])))),
              ),
            ),
            told?.more > 0 && h("div", { style: { padding: 8, fontSize: 12, color: "var(--df-fg-muted)" } }, sdk.t("variables.more", { count: told.more })),
          ),
    );
  }

  function Kernel({ session }) {
    const { list, chosen } = session.kernels;
    const { state, kernel } = session.kernel;
    const names = (list ?? []).map(({ name }) => name);
    const options = (list ?? []).map(({ id, name, ready }) => {
      const same = names.filter((other) => other === name).length > 1;
      const full = same ? `${name} (${id})` : name;
      return { value: id, label: ready ? full : sdk.t("kernel.notReady", { name: full }) };
    });
    if (list) options.push({ value: REFRESH, label: sdk.t("kernel.refresh") });
    const choose = (id) => (id === REFRESH ? void session.find(true) : id !== chosen && session.choose(id));
    return h(
      "div",
      { style: { marginLeft: "auto", display: "flex", alignItems: "center", gap: 8, minWidth: 0 } },
      (state === "starting" || !list) && h(ui.Spinner, { className: "size-3" }),
      h("span", { role: "status", style: { fontSize: 12, color: state === "failed" || state === "gone" ? "var(--df-danger)" : "var(--df-fg-muted)", whiteSpace: "nowrap" } }, sdk.t(`kernel.state.${state}`)),
      h("div", { title: chosen ?? kernel?.id, style: { minWidth: 0, maxWidth: 280 } }, h(ui.Select, { size: "sm", value: chosen, options, onValueChange: choose, placeholder: sdk.t(list ? "kernel.none" : "kernel.looking"), disabled: !list || session.readonly, "aria-label": sdk.t("kernel.label") })),
    );
  }

  function Problem({ session }) {
    const { error, kernel, state } = session.kernel;
    const problem = session.failure ?? error;
    if (session.installing) return h(ui.Banner, { tone: "info" }, h("span", { style: { display: "flex", alignItems: "center", gap: 8 } }, h(ui.Spinner, { className: "size-3.5" }), sdk.t("kernel.installing")));
    if (!problem) return state === "gone" ? h(ui.Banner, { tone: "warning" }, sdk.t("kernel.ended")) : null;
    const missing = problem.code === "jupyter.ipykernel-missing" && kernel;
    const install = missing && h(ui.Button, { size: "sm", onClick: () => session.install(kernel.id) }, sdk.t("kernel.install"));
    return h(ui.Banner, { tone: "danger", actions: install || undefined }, failure(problem));
  }

  return function Notebook({ file }) {
    const session = useMemo(() => sessionOf(sdk, file), [file]);
    const [, redraw] = useReducer((n) => n + 1, 0);
    const [selected, setSelected] = useState(null);
    const [editing, setEditing] = useState(null);
    /** The place gone to last, `{cell, from, to}`. */
    const [target, setTarget] = useState(null);
    const [variables, setVariables] = useState(false);
    useEffect(() => {
      session.listeners.add(redraw);
      const detach = session.attach(file);
      redraw();
      return () => {
        session.listeners.delete(redraw);
        detach();
      };
    }, [session, file]);

    const select = useCallback((key) => setSelected(key), []);
    const edit = useCallback((key) => {
      setEditing(key);
      if (key) setSelected(key);
    }, []);
    /** Runs a cell, or shows its Markdown; `on` goes to the next, which is made if need be. */
    const run = useCallback(
      (key, on) => {
        const { cells } = session.notebook;
        const at = cells.findIndex((cell) => cell.key === key);
        if (at < 0) return;
        if (cells[at].type === "code") session.run([key]);
        setEditing(null);
        if (on) setSelected(cells[at + 1]?.key ?? (session.readonly ? key : session.add(key, "code")));
      },
      [session],
    );
    const define = useCallback(
      async (key, offset) => {
        try {
          const found = await session.define(key, offset);
          if (found?.cell) {
            setSelected(found.cell);
            setTarget(found);
          } else if (found?.path) {
            sdk.openFile(found.path, { line: found.line - 1, from: found.from, to: found.to });
          } else {
            ui.toast({ title: sdk.t("define.none"), tone: "info" });
          }
        } catch (error) {
          ui.toast({ title: failure(error), tone: "danger" });
        }
      },
      [session],
    );
    const add = (type) => {
      const key = session.add(selected, type);
      if (type === "markdown") setEditing(key);
      setSelected(key);
    };

    const { notebook, readonly, states } = session;
    if (!notebook) return session.files.length > 0 ? h(ui.Empty, { title: sdk.t("notebook.unreadable"), description: sdk.t("notebook.unreadable.hint") }) : null;
    const { cells } = notebook;
    const at = cells.findIndex((cell) => cell.key === selected);
    const removeSelected = () => {
      const next = cells[at + 1] ?? cells[at - 1];
      session.remove(selected);
      setSelected(next?.key ?? null);
    };
    const busy = states.size > 0 || session.kernel.state === "starting";
    const alive = ["starting", "idle", "busy"].includes(session.kernel.state);
    const language = codeName(notebook);
    const code = cells.filter((cell) => cell.type === "code");
    const problems = code.flatMap((cell) => session.problems.get(cell.key) ?? []);
    /** Goes to the mistake after the one gone to last. */
    const nextProblem = () => {
      const last = problems.findIndex((one) => one.cell === target?.cell && one.from === target.from);
      const next = problems[(last + 1) % problems.length];
      setSelected(next.cell);
      setTarget({ ...next });
    };
    return h(
      "div",
      { style: { display: "flex", flexDirection: "column", flex: 1, minHeight: 0 } },
      h(
        "div",
        { role: "toolbar", "aria-label": sdk.t("notebook.toolbar"), style: { display: "flex", alignItems: "center", gap: 2, padding: "4px 12px", borderBottom: "1px solid var(--df-border)" } },
        !readonly && [
          h(ui.Button, { key: "code", size: "sm", variant: "ghost", onClick: () => add("code") }, icon("add"), sdk.t("type.code")),
          h(ui.Button, { key: "markdown", size: "sm", variant: "ghost", onClick: () => add("markdown") }, icon("add"), sdk.t("type.markdown")),
          h("span", { key: "line", style: LINE }),
          h("div", { key: "type", style: { width: 112 } }, h(ui.Select, { size: "sm", value: cells[at]?.type ?? null, "aria-label": sdk.t("cell.type"), options: TYPES, disabled: at < 0 || states.has(selected), onValueChange: (next) => next !== cells[at].type && session.retype(selected, next) })),
          act("up", "cell.up", () => session.move(selected, -1), { key: "up", disabled: at < 1 }),
          act("down", "cell.down", () => session.move(selected, 1), { key: "down", disabled: at < 0 || at === cells.length - 1 }),
          act("remove", "cell.remove", removeSelected, { key: "remove", disabled: at < 0 || states.has(selected) }),
          h("span", { key: "line2", style: LINE }),
          act("all", "action.runAll", () => session.run(code.map((cell) => cell.key)), { key: "all", disabled: code.length === 0 }),
          act("stop", "action.interrupt", () => void session.ask("interrupt"), { key: "stop", disabled: !busy }),
          act("restart", "action.restart", () => void session.ask("restart"), { key: "restart", disabled: !alive }),
          act("end", "action.end", () => void session.ask("stop"), { key: "end", disabled: !alive }),
          act("clear", "action.clear", () => session.clear(), { key: "clear", disabled: code.every((cell) => cell.outputs.length === 0 && cell.count === null) }),
          h("span", { key: "line3", style: LINE }),
        ],
        act("variables", "variables.title", () => setVariables((shown) => !shown), { "aria-pressed": variables, ...(variables ? { style: { background: "var(--df-active)" } } : {}) }),
        h(Export, { session }),
        problems.length > 0 && h(ui.Button, { size: "sm", variant: "ghost", title: sdk.t("problem.next"), onClick: nextProblem }, h("span", { style: { display: "flex", color: "var(--df-warning)" } }, icon("problem")), sdk.t("problem.count", { count: problems.length })),
        h(Kernel, { session }),
      ),
      h(Problem, { session }),
      h("div", { style: { flex: 1, minHeight: 0, display: "flex" } }, h(
        "div",
        { style: { flex: 1, minWidth: 0, overflow: "auto", padding: "8px 0 80px" } },
        cells.map((cell, index) =>
          h(Cell, {
            key: cell.key,
            session,
            cell,
            index,
            state: states.get(cell.key),
            asks: session.asks?.cell === cell.key ? session.asks : null,
            selected: selected === cell.key,
            editing: editing === cell.key,
            language,
            readonly,
            found: session.problems.get(cell.key),
            target: target?.cell === cell.key ? target : null,
            onSelect: select,
            onRun: run,
            onEdit: edit,
            onDefinition: define,
          }),
        ),
        cells.length === 0 && h(ui.Empty, { title: sdk.t("notebook.empty") }),
      ), variables && h(Variables, { session })),
    );
  };
}
