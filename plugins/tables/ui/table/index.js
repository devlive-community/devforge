// The table editor for files of separated values. A UI module: the host passes its React and
// components, and the file; styling uses them and the design variables.
//
// One text field lies over the chosen cell and has the focus all the time, unseen until the cell
// is edited. So typing starts an edit with any input method, and copying and pasting work as in
// any field. Only the rows and columns in view are drawn.

import {
  DELIMITERS, deleteColumns, deleteRows, fromClipboard, guessDelimiter, hasHeader, insertColumn, insertRows, isNumber, letters, parse, setCell, shownRows, statistics, toClipboard, toMarkdown, uneven,
  valueOf, widthOf, write,
} from "./document.js";

const ROW = 26;
const SMALLEST = 48;
const WIDEST = 360;
/** Rows drawn above and below those in view. */
const MORE = 6;
/** The row of the column names, as a place in the table. */
const HEAD = -1;

/** How files are shown, while a tab has them open. */
const known = new Map();

export default function define(sdk) {
  const { React, ui } = sdk;
  const h = React.createElement;
  const { useCallback, useDeferredValue, useEffect, useLayoutEffect, useMemo, useReducer, useRef, useState } = React;

  const LINE = "1px solid var(--df-border)";
  const CELL = {
    position: "absolute", height: ROW, lineHeight: `${ROW - 1}px`, padding: "0 6px", boxSizing: "border-box", overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "pre",
    borderRight: LINE, borderBottom: LINE, cursor: "default", userSelect: "none", WebkitUserSelect: "none",
  };
  const oneLine = (value) => value.replace(/\r\n|\r|\n/g, " ⏎ ");
  const between = (value, least, most) => Math.max(least, Math.min(most, value));
  /** About how wide a text is, wide characters counting twice. */
  const long = (text) => [...text.slice(0, 60)].reduce((sum, char) => sum + (char > "\u2e7f" ? 2 : 1), 0);

  /** The table, how it is shown, and what changes it. */
  function useTable(file) {
    const [version, redraw] = useReducer((n) => n + 1, 0);
    const state = useRef(null);
    const read = useCallback((delimiter, header) => {
      const text = file.text();
      const table = parse(text, delimiter ?? guessDelimiter(text, file.name));
      state.current = { table, header: header ?? hasHeader(table) };
    }, [file]);
    if (!state.current) {
      const as = known.get(file.path);
      read(as?.delimiter, as?.header);
    }
    const keep = () => known.set(file.path, { delimiter: state.current.table.delimiter, header: state.current.header });
    const show = (delimiter, header) => {
      read(delimiter, header);
      keep();
      redraw();
    };
    useEffect(() => {
      keep();
      const stops = [
        file.onText(() => {
          read(state.current.table.delimiter, state.current.header);
          redraw();
        }),
        file.onClosed(() => known.delete(file.path)),
      ];
      return () => stops[0]();
    }, [file, read]);
    const change = (edit) => {
      if (file.readonly || edit(state.current.table) === false) return false;
      file.setText(write(state.current.table));
      redraw();
      return true;
    };
    return { ...state.current, version, show, change };
  }

  return function Table({ file }) {
    const { table, header, version, show, change } = useTable(file);
    const [sort, setSort] = useState(null);
    const [filter, setFilter] = useState("");
    // Counts what may put rows elsewhere: a changed cell leaves its row where it is.
    const [placed, place] = useReducer((n) => n + 1, 0);
    // `row` counts the rows shown.
    const [chosen, setChosen] = useState({ row: 0, column: 0, toRow: 0, toColumn: 0 });
    const [editing, setEditing] = useState(null);
    const [sizes, setSizes] = useState({});
    const [menu, setMenu] = useState(null);
    const [view, setView] = useState({ top: 0, left: 0, width: 800, height: 600 });
    const box = useRef(null);
    const field = useRef(null);
    const dragging = useRef(false);

    const order = useMemo(() => shownRows(table, { header, filter, sort }), [table, header, filter, sort, placed]);
    const width = widthOf(table);
    const wrong = useMemo(() => uneven(table), [table, version]);
    const columns = useMemo(() => {
      const rows = order.slice(0, 200).map((index) => table.rows[index].cells);
      let left = Math.max(40, 18 + String(table.rows.length).length * 8);
      return Array.from({ length: width }, (_, at) => {
        const name = header ? valueOf(table.rows[0]?.cells[at]) : letters(at);
        const values = rows.map((cells) => valueOf(cells[at])).filter((value) => value !== "");
        const longest = Math.max(long(name) + 3, ...values.map(long));
        const size = sizes[at] ?? between(longest * 7.5 + 16, SMALLEST, WIDEST);
        const column = { name, left, size, number: values.length > 0 && values.every(isNumber) };
        left += size;
        return column;
      });
    }, [table, header, sizes, width, order, version]);
    const gutter = columns[0]?.left ?? 40;
    const total = columns.length ? columns.at(-1).left + columns.at(-1).size : gutter;

    // Rows may be gone after a change, a filter or undoing.
    const least = header && table.rows.length > 0 ? HEAD : 0;
    const row = between(chosen.row, least, Math.max(least, order.length - 1));
    const column = between(chosen.column, 0, Math.max(0, width - 1));
    const toRow = row === HEAD ? HEAD : between(chosen.toRow, 0, Math.max(0, order.length - 1));
    const toColumn = between(chosen.toColumn, 0, Math.max(0, width - 1));
    const range = { top: Math.min(row, toRow), bottom: Math.max(row, toRow), left: Math.min(column, toColumn), right: Math.max(column, toColumn) };
    const indexOf = (at) => (at === HEAD ? 0 : order[at]);
    const valueAt = (at, col) => valueOf(table.rows[indexOf(at)]?.cells[col]);
    const some = width > 0 && indexOf(row) !== undefined;
    const value = some ? valueAt(row, column) : "";
    const single = range.top === range.bottom && range.left === range.right;

    useLayoutEffect(() => {
      const at = box.current;
      if (!at) return undefined;
      const look = () => setView({ top: at.scrollTop, left: at.scrollLeft, width: at.clientWidth, height: at.clientHeight });
      look();
      const watch = new ResizeObserver(look);
      watch.observe(at);
      at.addEventListener("scroll", look, { passive: true });
      return () => {
        watch.disconnect();
        at.removeEventListener("scroll", look);
      };
    }, [width === 0]);

    const focus = () => field.current?.focus({ preventScroll: true });
    // The tab was opened or shown: the table takes the keys the pane has.
    useEffect(() => {
      const pane = box.current?.closest("[data-file-pane]");
      if (!pane) return undefined;
      const take = (event) => event.target === pane && focus();
      if (document.activeElement === pane) focus();
      pane.addEventListener("focus", take);
      return () => pane.removeEventListener("focus", take);
    }, [width === 0]);
    // What is typed takes the place of the text, which is there to be copied.
    useLayoutEffect(() => {
      if (!editing && document.activeElement === field.current) field.current?.select();
    }, [row, column, value, editing]);
    // Not when typing started the edit: its caret is where it belongs.
    useLayoutEffect(() => {
      if (editing?.whole) field.current?.setSelectionRange(editing.text.length, editing.text.length);
    }, [editing?.whole, editing?.index, editing?.column]);

    const reveal = (at, col) => {
      const area = box.current;
      const target = columns[col];
      if (!area || !target) return;
      if (at >= 0) {
        const top = at * ROW;
        if (top < area.scrollTop) area.scrollTop = top;
        else if (top + 2 * ROW > area.scrollTop + area.clientHeight) area.scrollTop = top + 2 * ROW - area.clientHeight;
      }
      if (target.left - gutter < area.scrollLeft) area.scrollLeft = target.left - gutter;
      else if (target.left + target.size > area.scrollLeft + area.clientWidth) area.scrollLeft = Math.min(target.left - gutter, target.left + target.size - area.clientWidth);
    };
    const choose = (at, col, extend = false) => {
      const next = { row: between(at, extend && row !== HEAD ? 0 : least, order.length - 1), column: between(col, 0, width - 1) };
      setChosen(extend ? { row, column, toRow: next.row, toColumn: next.column } : { ...next, toRow: next.row, toColumn: next.column });
      reveal(next.row, next.column);
    };

    const commit = () => {
      if (!editing) return;
      setEditing(null);
      const { index, column: at, text } = editing;
      if (table.rows[index]) change((now) => setCell(now, index, at, text));
    };
    const edit = (text) => {
      if (some && !file.readonly) setEditing({ index: indexOf(row), column, text: text ?? value, whole: text === undefined });
    };
    /** Changes the rows or columns themselves; what is sorted is sorted anew. */
    const reshape = (how) => {
      if (change(how)) place();
      focus();
    };
    const rowsChosen = () => Array.from({ length: range.bottom - range.top + 1 }, (_, n) => indexOf(range.top + n)).filter((index) => index !== undefined);
    const addRow = (below) => {
      const at = order.length === 0 || row === HEAD ? (header && table.rows.length ? 1 : 0) : order[below ? range.bottom : range.top] + (below ? 1 : 0);
      reshape((now) => insertRows(now, at));
      if (!sort && !filter) setChosen({ row: at - (header && table.rows.length > 1 ? 1 : 0), column, toRow: at - (header && table.rows.length > 1 ? 1 : 0), toColumn: column });
    };
    const addColumn = (at) => {
      reshape((now) => (now.rows.length ? insertColumn(now, at) : insertRows(now, 0)));
      setSizes({});
      setSort(null);
      setChosen({ row, column: at, toRow: row, toColumn: at });
    };
    const removeColumns = () => {
      reshape((now) => deleteColumns(now, range.left, range.right));
      setSizes({});
      setSort(null);
    };
    const clear = () =>
      change((now) => {
        let changed = false;
        for (const index of rowsChosen()) for (let at = range.left; at <= range.right; at += 1) if (at < now.rows[index].cells.length && setCell(now, index, at, "")) changed = true;
        return changed;
      });

    const copied = () => rowsChosen().map((index) => Array.from({ length: range.right - range.left + 1 }, (_, n) => valueOf(table.rows[index].cells[range.left + n])));
    const copyMarkdown = () => {
      const names = columns.slice(range.left, range.right + 1).map((one) => one.name);
      const values = range.top === HEAD ? [] : copied();
      // The names alone are asked for with all that is below them.
      const all = () => order.map((index) => names.map((_, n) => valueOf(table.rows[index].cells[range.left + n])));
      void navigator.clipboard?.writeText(toMarkdown(names, range.top === HEAD ? all() : values));
    };
    // Counting a large choice on every movement of the mouse would hold it up.
    const counted = useDeferredValue(single ? null : `${range.top} ${range.bottom} ${range.left} ${range.right}`);
    const stats = useMemo(() => {
      if (counted === null) return null;
      const [top, bottom, left, right] = counted.split(" ").map(Number);
      const values = [];
      for (let at = Math.max(0, top); at <= bottom; at += 1) {
        const cells = table.rows[order[at]]?.cells;
        if (cells) for (let col = left; col <= right; col += 1) values.push(valueOf(cells[col]));
      }
      return statistics(values);
    }, [counted, table, order, version]);

    const onCopy = (event, cut) => {
      if (editing || !some) return;
      event.preventDefault();
      event.clipboardData.setData("text/plain", toClipboard(copied()));
      if (cut) clear();
    };
    const onPaste = (event) => {
      if (editing || !some) return;
      event.preventDefault();
      const cells = fromClipboard(event.clipboardData.getData("text/plain"));
      if (cells.length === 0 || file.readonly) return;
      // One cell fills all that are chosen; more go down and to the right from the first.
      const fill = cells.length === 1 && cells[0].length === 1;
      const height = fill ? range.bottom - range.top + 1 : cells.length;
      const across = fill ? range.right - range.left + 1 : Math.max(...cells.map((line) => line.length));
      const added = range.top === HEAD || filter || sort ? 0 : Math.max(0, range.top + height - order.length);
      const done = change((now) => {
        let changed = added > 0;
        const rows = Array.from({ length: height }, (_, n) => indexOf(range.top + n));
        if (added) {
          const at = now.rows.length;
          insertRows(now, at, added);
          for (let n = 0; n < added; n += 1) rows[height - added + n] = at + n;
        }
        rows.forEach((index, n) => {
          if (index === undefined) return;
          (fill ? Array(across).fill(cells[0][0]) : cells[n]).forEach((text, m) => {
            if (setCell(now, index, range.left + m, text)) changed = true;
          });
        });
        return changed;
      });
      if (done && added) place();
      setChosen({ row: range.top, column: range.left, toRow: range.top + height - 1, toColumn: range.left + across - 1 });
    };

    const onKeyDown = (event) => {
      if (event.nativeEvent.isComposing || event.keyCode === 229) return;
      const { key, shiftKey } = event;
      const far = event.metaKey || event.ctrlKey;
      const done = () => event.preventDefault();
      if (editing) {
        if (key === "Escape") {
          done();
          event.stopPropagation();
          setEditing(null);
        } else if (key === "Enter" && !shiftKey && !event.altKey) {
          done();
          commit();
          choose(row + 1, column);
        } else if (key === "Tab") {
          done();
          commit();
          choose(row, column + (shiftKey ? -1 : 1));
        }
        return;
      }
      const page = Math.max(1, Math.floor(view.height / ROW) - 2);
      const [fromRow, fromColumn] = shiftKey ? [toRow, toColumn] : [row, column];
      const moves = {
        ArrowUp: [far ? 0 : fromRow - 1, fromColumn],
        ArrowDown: [far ? order.length - 1 : fromRow + 1, fromColumn],
        ArrowLeft: [fromRow, far ? 0 : fromColumn - 1],
        ArrowRight: [fromRow, far ? width - 1 : fromColumn + 1],
        PageUp: [Math.max(0, fromRow - page), fromColumn],
        PageDown: [fromRow + page, fromColumn],
        Home: [far ? 0 : fromRow, 0],
        End: [far ? order.length - 1 : fromRow, width - 1],
      };
      if (moves[key]) {
        done();
        choose(...moves[key], shiftKey);
      } else if (key === "Tab" && (shiftKey ? column > 0 : column < width - 1)) {
        done();
        choose(row, column + (shiftKey ? -1 : 1));
      } else if (key === "Enter" || key === "F2") {
        done();
        edit();
      } else if (key === "Delete" || key === "Backspace") {
        done();
        clear();
      } else if (far && key.toLowerCase() === "a") {
        done();
        setChosen({ row: 0, column: 0, toRow: order.length - 1, toColumn: width - 1 });
      } else if (key === "ContextMenu" || (key === "F10" && shiftKey)) {
        done();
        const at = field.current.getBoundingClientRect();
        setMenu({ at: { x: at.left, y: at.bottom }, keyboard: true });
      }
    };

    /** The place under the pointer; none past the last row or column. */
    const placeAt = (event) => {
      const area = box.current.getBoundingClientRect();
      const x = event.clientX - area.left + view.left;
      const y = event.clientY - area.top;
      const at = y < ROW ? HEAD : Math.floor((y + view.top) / ROW) - 1;
      const col = event.clientX - area.left < gutter ? -1 : columns.findIndex((one) => x < one.left + one.size);
      return { at, col, gutter: event.clientX - area.left < gutter };
    };
    const onPointerDown = (event) => {
      if (event.target === field.current && editing) return;
      if (event.button !== 0 && event.button !== 2) return;
      const { at, col, gutter: side } = placeAt(event);
      event.preventDefault();
      commit();
      focus();
      if (at >= order.length || (col < 0 && !side)) return;
      if (event.button === 2) {
        const inside = at >= range.top && at <= range.bottom && (side || (col >= range.left && col <= range.right));
        if (inside) return;
      }
      if (side) {
        if (at !== HEAD) setChosen({ row: event.shiftKey ? row : at, column: 0, toRow: at, toColumn: width - 1 });
        return;
      }
      if (at === HEAD) {
        if (event.button === 2) setChosen({ row: Math.min(0, order.length - 1), column: col, toRow: order.length - 1, toColumn: col });
        return;
      }
      choose(at, col, event.shiftKey);
      if (event.button === 0) {
        dragging.current = true;
        event.currentTarget.setPointerCapture(event.pointerId);
      }
    };
    const onPointerMove = (event) => {
      if (!dragging.current) return;
      const { at, col } = placeAt(event);
      choose(Math.max(0, at), col < 0 ? toColumn : col, true);
    };
    const onDoubleClick = (event) => {
      const { at, col } = placeAt(event);
      if (col < 0 || file.readonly || at >= order.length || (at === HEAD && !header)) return;
      if (editing && event.target === field.current) return;
      setChosen({ row: at, column: col, toRow: at, toColumn: col });
      setEditing({ index: indexOf(at), column: col, text: valueAt(at, col), whole: true });
      focus();
    };
    const sortBy = (at) => {
      commit();
      setSort(sort?.column !== at ? { column: at, down: false } : sort.down ? null : { column: at, down: true });
    };
    const resize = (event, at) => {
      event.preventDefault();
      event.stopPropagation();
      const from = event.clientX - columns[at].size;
      const move = (next) => setSizes((now) => ({ ...now, [at]: Math.max(SMALLEST, next.clientX - from) }));
      const stop = () => {
        window.removeEventListener("pointermove", move);
        window.removeEventListener("pointerup", stop);
      };
      window.addEventListener("pointermove", move);
      window.addEventListener("pointerup", stop);
    };

    const item = (id, onSelect, disabled = false) => ({ kind: "item", id, label: sdk.t(`menu.${id}`), disabled, onSelect });
    const fixed = file.readonly;
    const entries = () => [
      item("copy", () => void navigator.clipboard?.writeText(toClipboard(copied())), !some),
      item("copyMarkdown", copyMarkdown, !some),
      { kind: "separator" },
      item("rowAbove", () => addRow(false), fixed),
      item("rowBelow", () => addRow(true), fixed),
      item("deleteRows", () => reshape((now) => deleteRows(now, rowsChosen())), fixed || order.length === 0 || row === HEAD),
      { kind: "separator" },
      item("columnLeft", () => addColumn(range.left), fixed),
      item("columnRight", () => addColumn(range.right + 1), fixed),
      item("deleteColumns", removeColumns, fixed || width === 0),
    ];

    const from = Math.max(0, Math.floor(view.top / ROW) - MORE);
    const rows = order.slice(from, from + Math.ceil(view.height / ROW) + 2 * MORE);
    const inView = columns.map((one, at) => ({ ...one, at })).filter((one) => one.left + one.size > view.left && one.left < view.left + view.width);
    const spot = columns[column];
    const lines = editing ? Math.min(8, editing.text.split("\n").length) : 1;

    const bar = h(
      "div",
      { role: "toolbar", "aria-label": sdk.t("table.toolbar"), style: { display: "flex", flexWrap: "wrap", alignItems: "center", gap: 8, padding: "4px 12px", borderBottom: LINE, fontSize: 12 } },
      h("div", { style: { width: 200 } }, h(ui.Input, { size: "sm", type: "search", value: filter, "aria-label": sdk.t("table.filter"), placeholder: sdk.t("table.filter"), onValueChange: (text) => { commit(); setFilter(text); } })),
      h("div", { style: { width: 132 } }, h(ui.Select, {
        size: "sm", value: table.delimiter, "aria-label": sdk.t("table.delimiter"),
        options: DELIMITERS.map((one, at) => ({ value: one, label: sdk.t(`delimiter.${["comma", "tab", "semicolon", "bar"][at]}`) })),
        onValueChange: (next) => { setEditing(null); setSort(null); setSizes({}); show(next, undefined); },
      })),
      h(ui.Checkbox, { checked: header, onCheckedChange: (on) => { setEditing(null); setSizes({}); show(table.delimiter, on === true); }, label: sdk.t("table.header") }),
      h(ui.Button, { size: "sm", variant: "ghost", disabled: fixed, onClick: () => addRow(true) }, sdk.t("table.addRow")),
      h(ui.Button, { size: "sm", variant: "ghost", disabled: fixed, onClick: () => addColumn(width === 0 ? 0 : range.right + 1) }, sdk.t("table.addColumn")),
      h("div", { style: { flex: 1 } }),
      wrong.length > 0 && h(ui.Button, {
        size: "sm", variant: "ghost", title: sdk.t("table.uneven.hint"),
        onClick: () => {
          // The next one after the chosen row, then the first again.
          const shown = wrong.map((index) => order.indexOf(index)).filter((at) => at >= 0);
          const next = shown.find((at) => at > row) ?? shown[0];
          if (next !== undefined) choose(next, 0);
          focus();
        },
      }, sdk.t("table.uneven", { count: wrong.length })),
    );
    const said = [];
    if (stats?.numbers) for (const what of ["sum", "average", "least", "most"]) said.push(sdk.t(`table.${what}`, { value: stats.numbers[what] }));
    if (stats) said.push(sdk.t("table.filled", { count: stats.filled }));
    const foot = h(
      "div",
      { style: { display: "flex", gap: 16, flexShrink: 0, height: 24, alignItems: "center", padding: "0 12px", borderTop: LINE, fontSize: 12, color: "var(--df-fg-muted)", whiteSpace: "nowrap", overflow: "hidden" } },
      h("div", { role: "group", "aria-label": sdk.t("table.statistics"), style: { flex: 1, minWidth: 0, display: "flex", gap: 16, overflow: "hidden", userSelect: "text", WebkitUserSelect: "text" } }, said.map((text) => h("span", { key: text }, text))),
      h("span", { role: "status" }, filter.trim()
        ? sdk.t("table.found", { count: order.length, total: table.rows.length - (header ? 1 : 0) })
        : sdk.t("table.size", { rows: order.length, columns: width })),
    );
    if (width === 0) {
      return h("div", { style: { display: "flex", flexDirection: "column", flex: 1, minHeight: 0 } }, bar,
        h("div", { style: { flex: 1, display: "flex", alignItems: "center", justifyContent: "center" } },
          h(ui.Empty, { title: sdk.t("table.empty"), action: fixed ? undefined : h(ui.Button, { size: "sm", onClick: () => addRow(true) }, sdk.t("table.addRow")) })));
    }
    return h(
      "div",
      { style: { display: "flex", flexDirection: "column", flex: 1, minHeight: 0 } },
      bar,
      h(
        "div",
        {
          ref: box, role: "grid", "aria-label": file.name, "aria-rowcount": order.length + 1, "aria-colcount": width, "aria-readonly": fixed,
          onPointerDown, onPointerMove, onPointerUp: () => { dragging.current = false; }, onDoubleClick,
          onContextMenu: (event) => { event.preventDefault(); setMenu({ at: { x: event.clientX, y: event.clientY } }); },
          style: { position: "relative", flex: 1, minHeight: 0, overflow: "auto", fontSize: 12, fontFamily: "var(--font-mono)", background: "var(--df-surface)" },
        },
        h(
          "div",
          { style: { position: "relative", width: total, height: (order.length + 1) * ROW } },
          h(
            "div",
            { role: "row", style: { position: "sticky", top: 0, height: ROW, zIndex: 3, background: "var(--df-surface)" } },
            inView.map((one) =>
              h(
                "div",
                { key: one.at, role: "columnheader", "aria-sort": sort?.column === one.at ? (sort.down ? "descending" : "ascending") : "none", title: one.name, style: { ...CELL, left: one.left, width: one.size, fontWeight: 600, background: one.at >= range.left && one.at <= range.right ? "var(--df-active)" : "var(--df-hover)", paddingRight: 22 } },
                oneLine(one.name),
                h("button", {
                  type: "button", "aria-label": sdk.t("table.sort", { name: one.name || letters(one.at) }), title: sdk.t("table.sort", { name: one.name || letters(one.at) }), tabIndex: -1,
                  onPointerDown: (event) => event.stopPropagation(), onDoubleClick: (event) => event.stopPropagation(), onClick: () => { sortBy(one.at); focus(); },
                  style: { position: "absolute", right: 5, top: 0, width: 16, height: ROW - 1, padding: 0, border: 0, background: "none", cursor: "default", fontSize: 10, color: sort?.column === one.at ? "var(--df-primary)" : "var(--df-fg-subtle)" },
                }, sort?.column === one.at ? (sort.down ? "▼" : "▲") : "↕"),
                h("div", { onPointerDown: (event) => resize(event, one.at), onDoubleClick: (event) => { event.stopPropagation(); setSizes(({ [one.at]: _, ...rest }) => rest); }, style: { position: "absolute", right: 0, top: 0, width: 5, height: ROW, cursor: "col-resize" } }),
              )),
            h("div", { style: { ...CELL, position: "sticky", left: 0, width: gutter, zIndex: 1, background: "var(--df-hover)" } }),
          ),
          rows.map((index, n) => {
            const at = from + n;
            const { cells } = table.rows[index];
            return h(
              "div",
              { key: index, role: "row", "aria-rowindex": at + 2, style: { position: "absolute", top: (at + 1) * ROW, left: 0, width: total, height: ROW } },
              inView.map((one) => {
                const text = valueOf(cells[one.at]);
                const inside = at >= range.top && at <= range.bottom && one.at >= range.left && one.at <= range.right;
                return h("div", {
                  key: one.at, role: "gridcell", "aria-colindex": one.at + 1, "aria-selected": inside, title: long(text) * 7.5 + 12 > one.size ? text : undefined,
                  style: { ...CELL, left: one.left, width: one.size, textAlign: one.number ? "right" : "left", background: inside && !single ? "var(--df-active)" : one.at >= cells.length ? "var(--df-hover)" : undefined },
                }, oneLine(text));
              }),
              h("div", { role: "rowheader", style: { ...CELL, position: "sticky", left: 0, width: gutter, zIndex: 1, textAlign: "right", color: "var(--df-fg-subtle)", background: at >= range.top && at <= range.bottom ? "var(--df-active)" : "var(--df-surface)" } }, index + 1),
            );
          }),
          some && h("textarea", {
            ref: field, "data-undo": editing ? undefined : "file", spellCheck: false, readOnly: fixed, rows: 1,
            "aria-label": sdk.t("table.cell", { row: indexOf(row) + 1, column: spot.name || letters(column) }),
            // With nothing chosen in it, a field has nothing to copy.
            value: editing ? editing.text : value || " ",
            onChange: (event) => (editing ? setEditing({ ...editing, text: event.target.value }) : edit(event.target.value)),
            onFocus: (event) => !editing && event.target.select(),
            onBlur: commit, onKeyDown, onCopy: (event) => onCopy(event, false), onCut: (event) => onCopy(event, true), onPaste,
            style: {
              position: "absolute", zIndex: row === HEAD ? 4 : 2, left: spot.left, top: row === HEAD ? view.top : (row + 1) * ROW, width: editing ? Math.max(spot.size, 160) : spot.size, height: editing ? lines * 18 + 8 : ROW,
              boxSizing: "border-box", margin: 0, padding: "3px 5px", resize: "none", outline: "none", overflow: editing ? "auto" : "hidden", font: "inherit", lineHeight: "18px", whiteSpace: "pre",
              border: "2px solid var(--df-primary)", borderRadius: 0, pointerEvents: editing ? "auto" : "none", caretColor: editing ? undefined : "transparent",
              color: editing ? "var(--df-fg)" : "transparent", background: editing ? "var(--df-surface)" : "transparent",
            },
          }),
          !editing && h("style", null, "[data-undo=file]::selection { background: transparent; color: transparent }"),
        ),
      ),
      foot,
      menu ? h(ui.ContextMenu, { entries: entries(), at: menu.at, keyboard: menu.keyboard, onClose: () => { setMenu(null); focus(); } }) : null,
    );
  };
}
