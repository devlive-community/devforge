// The viewer of archives: their files as a tree, each opened with a double click. A UI module:
// the host passes its React and components, and the file.

import { matching, rowsOf, sizeOf, timeOf, treeOf } from "./list.js";

const ROW = 24;
const NUMBER = { width: 80, flexShrink: 0, textAlign: "right", color: "var(--df-fg-muted)" };
const TIME = { width: 130, flexShrink: 0, textAlign: "right", color: "var(--df-fg-muted)" };

export default function define(sdk) {
  const { React, ui } = sdk;
  const h = React.createElement;
  const { useEffect, useLayoutEffect, useMemo, useRef, useState } = React;
  const LINE = "1px solid var(--df-border)";

  function List({ file, tree, root, wanted }) {
    const box = useRef(null);
    const [open, setOpen] = useState(() => new Set(tree.kids.length === 1 && tree.kids[0].kids ? [rowsOf(tree, new Set())[0].node.path] : []));
    const [chosen, setChosen] = useState(null);
    const [view, setView] = useState({ top: 0, height: 600 });
    const rows = useMemo(() => (wanted.trim() ? matching(tree, wanted) : rowsOf(tree, open)), [tree, wanted, open]);
    const at = rows.findIndex(({ node }) => node.path === chosen);
    useLayoutEffect(() => {
      const element = box.current;
      const measure = () => element.clientHeight && setView((old) => ({ ...old, height: element.clientHeight }));
      measure();
      const watch = new ResizeObserver(measure);
      watch.observe(element);
      return () => watch.disconnect();
    }, []);
    useEffect(() => void (box.current.scrollTop = 0), [wanted]);

    const toggle = ({ path }, on = !open.has(path)) => setOpen((old) => {
      const next = new Set(old);
      if (on) next.add(path);
      else next.delete(path);
      return next;
    });
    const enter = (node) => {
      if (node.kids) toggle(node);
      else if (node.locked) ui.toast({ title: sdk.t("archive.locked", { name: node.name }), tone: "warning" });
      else sdk.openFile(root + node.path);
    };
    const choose = (index) => {
      const row = rows[Math.max(0, Math.min(rows.length - 1, index))];
      if (!row) return;
      setChosen(row.node.path);
      const [element, top] = [box.current, rows.indexOf(row) * ROW];
      if (top < element.scrollTop) element.scrollTop = top;
      else if (top + ROW > element.scrollTop + element.clientHeight) element.scrollTop = top + ROW - element.clientHeight;
    };
    const key = (event) => {
      if (event.altKey || event.metaKey || event.ctrlKey) return;
      const step = { ArrowUp: -1, ArrowDown: 1, PageUp: -20, PageDown: 20, Home: -rows.length, End: rows.length }[event.key];
      const row = rows[at];
      const isOpen = row?.node.kids && open.has(row.node.path);
      if (step) choose(at < 0 ? (event.key === "End" ? rows.length : 0) : at + step);
      else if (event.key === "Enter" && row) enter(row.node);
      else if (event.key === "ArrowRight" && row?.node.kids && !wanted.trim()) isOpen ? choose(at + 1) : toggle(row.node, true);
      else if (event.key === "ArrowLeft" && row && !wanted.trim()) isOpen ? toggle(row.node, false) : choose(rows.findLastIndex((one, i) => i < at && one.depth < row.depth));
      else return;
      event.preventDefault();
    };
    const [first, last] = [Math.max(0, Math.floor(view.top / ROW) - 6), Math.min(rows.length, Math.ceil((view.top + view.height) / ROW) + 6)];
    return h(React.Fragment, null,
      h("div", { "aria-hidden": true, style: { display: "flex", gap: 8, padding: "4px 12px", borderBottom: LINE, color: "var(--df-fg-muted)", fontSize: 11, flexShrink: 0 } },
        h("span", { style: { flex: 1 } }, sdk.t("archive.name")), h("span", { style: NUMBER }, sdk.t("archive.size")), h("span", { style: NUMBER }, sdk.t("archive.packed")), h("span", { style: TIME }, sdk.t("archive.written"))),
      h("div", {
        ref: box, role: "tree", tabIndex: 0, "aria-label": file.name, onKeyDown: key, onScroll: ({ currentTarget }) => setView((old) => ({ ...old, top: currentTarget.scrollTop })),
        style: { flex: 1, minHeight: 0, overflow: "auto", outline: "none", userSelect: "none", WebkitUserSelect: "none" },
      },
      rows.length ? null : h("p", { style: { padding: 12, color: "var(--df-fg-muted)" } }, sdk.t(wanted.trim() ? "archive.notFound" : "archive.empty")),
      h("div", { role: "presentation", style: { position: "relative", height: rows.length * ROW } }, rows.slice(first, last).map(({ node, depth, label }, i) => {
        const isOpen = node.kids ? open.has(node.path) : undefined;
        return h("div", {
          key: node.path, role: "treeitem", "aria-label": label, "aria-level": depth + 1, "aria-expanded": isOpen, "aria-selected": node.path === chosen,
          onMouseDown: (event) => event.button === 0 && setChosen(node.path), onDoubleClick: () => enter(node),
          style: {
            position: "absolute", top: (first + i) * ROW, left: 0, right: 0, height: ROW, lineHeight: `${ROW}px`, display: "flex", gap: 8, padding: `0 12px 0 ${8 + depth * 16}px`, boxSizing: "border-box",
            background: node.path === chosen ? "color-mix(in srgb, var(--df-accent) 18%, transparent)" : undefined,
          },
        },
        h("span", { onClick: () => node.kids && toggle(node), style: { width: 12, flexShrink: 0, fontSize: 14, color: "var(--df-fg-muted)", textAlign: "center" } }, node.kids ? (isOpen ? "▾" : "▸") : ""),
        h("span", { title: node.path, style: { flex: 1, minWidth: 0, overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" } }, label, node.locked ? ` ${sdk.t("archive.password")}` : "", node.kids ? h("span", { style: { color: "var(--df-fg-muted)", marginLeft: 8 } }, node.count) : null),
        h("span", { style: NUMBER }, sizeOf(node.size)), h("span", { style: NUMBER }, sizeOf(node.packed)), h("span", { style: TIME }, timeOf(node.written)));
      }))));
  }

  return function Viewer({ file }) {
    const [found, setFound] = useState(null);
    const [problem, setProblem] = useState(null);
    const [attempt, setAttempt] = useState(0);
    const [wanted, setWanted] = useState("");
    useEffect(() => {
      let live = true;
      setProblem(null);
      file.entries().then(
        ({ root, entries }) => live && setFound({ root, tree: treeOf(entries) }),
        (reason) => {
          if (!live) return;
          setFound(null);
          setProblem(reason.message);
        },
      );
      return () => {
        live = false;
      };
    }, [file, attempt]);
    if (!found) {
      return h("div", { style: { display: "flex", flex: 1, alignItems: "center", justifyContent: "center", padding: 24 } },
        problem
          ? h(ui.Empty, { title: problem, action: h(ui.Button, { onClick: () => setAttempt((n) => n + 1) }, sdk.t("archive.again")) })
          : h("div", { style: { display: "flex", gap: 8, alignItems: "center" } }, h(ui.Spinner, { label: sdk.t("archive.opening") }), sdk.t("archive.opening")));
    }
    const { tree, root } = found;
    const ask = () => {
      if (!sdk.ai.toAgent({ path: file.path })) ui.toast({ title: sdk.t("archive.noAgent"), tone: "warning" });
    };
    return h("div", { style: { display: "flex", flexDirection: "column", flex: 1, minHeight: 0, fontSize: 12 } },
      h("div", { role: "toolbar", "aria-label": sdk.t("archive.toolbar"), style: { display: "flex", alignItems: "center", gap: 8, padding: "6px 8px", borderBottom: LINE, flexShrink: 0 } },
        h("div", { style: { width: 240 } }, h(ui.Input, { size: "sm", value: wanted, placeholder: sdk.t("archive.find"), "aria-label": sdk.t("archive.find"), onValueChange: setWanted })),
        h("span", { style: { flex: 1, color: "var(--df-fg-muted)", whiteSpace: "nowrap", overflow: "hidden", textOverflow: "ellipsis" } }, sdk.t("archive.about", { count: tree.count, size: sizeOf(tree.size), packed: sizeOf(tree.packed) })),
        sdk.ai?.toAgent ? h(ui.Button, { size: "sm", variant: "secondary", onClick: ask }, sdk.t("archive.ask")) : null),
      h(List, { file, tree, root, wanted }));
  };
}
