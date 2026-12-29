// The viewer of Office documents: text documents and slides as their words, tables and pictures,
// workbooks as grids. A UI module: the host passes its React and components, and the file.

import { ROW, boxOf, cellsText, columnAt, edges, findCells, nameOf } from "./grid.js";
import { openOffice, why } from "./open.js";
import { lettersOf } from "./sheets.js";
import { textOf } from "./text.js";

const PICTURES = { png: "image/png", jpg: "image/jpeg", jpeg: "image/jpeg", gif: "image/gif", bmp: "image/bmp", webp: "image/webp", svg: "image/svg+xml" };
const SIZES = [0, 22, 18, 16, 14, 13, 13];
const HEAD = 48;

let viewers = 0;

export default function define(sdk) {
  const { React, ui } = sdk;
  const h = React.createElement;
  const { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } = React;
  const LINE = "1px solid var(--df-border)";
  const between = (value, least, most) => Math.max(least, Math.min(most, value));

  function Picture({ zip, part, about }) {
    const [url, setUrl] = useState(null);
    useEffect(() => {
      const type = PICTURES[part.split(".").pop().toLowerCase()];
      if (!type) return setUrl("");
      let live = true;
      let made = "";
      zip.bytes(part).then((bytes) => {
        if (!live) return;
        made = bytes ? URL.createObjectURL(new Blob([bytes], { type })) : "";
        setUrl(made);
      }, () => live && setUrl(""));
      return () => {
        live = false;
        if (made) URL.revokeObjectURL(made);
      };
    }, [zip, part]);
    return url
      ? h("img", { src: url, alt: about || sdk.t("office.picture"), style: { display: "block", maxWidth: "100%", maxHeight: 640, margin: "8px 0" } })
      : h("p", { style: { color: "var(--df-fg-muted)", margin: "8px 0" } }, about ? `${sdk.t("office.picture")}: ${about}` : sdk.t("office.picture"));
  }

  function Runs({ runs }) {
    return runs.map((run, i) => {
      const style = {
        fontWeight: run.bold ? 600 : undefined, fontStyle: run.italic ? "italic" : undefined,
        textDecoration: [run.under && "underline", run.strike && "line-through"].filter(Boolean).join(" ") || undefined,
        ...(run.raise ? { verticalAlign: run.raise > 0 ? "super" : "sub", fontSize: "0.75em" } : {}),
      };
      const web = /^(https?|mailto):/i.test(run.link ?? "");
      return web
        ? h("a", { key: i, href: run.link, title: run.link, onClick: (event) => { event.preventDefault(); void sdk.openUrl(run.link); }, style: { ...style, color: "var(--df-accent)" } }, run.text)
        : h("span", { key: i, style }, run.text);
    });
  }

  function Blocks({ blocks, zip }) {
    return blocks.map((block, i) => {
      if (block.kind === "picture") return h(Picture, { key: i, zip, part: block.part, about: block.about });
      if (block.kind === "table") {
        return h("table", { key: i, style: { borderCollapse: "collapse", margin: "8px 0" } }, h("tbody", null, block.rows.map((row, r) =>
          h("tr", { key: r }, row.map((cell, c) => h("td", { key: c, colSpan: cell.span, style: { border: LINE, borderTopStyle: cell.more ? "hidden" : "solid", padding: "2px 8px", verticalAlign: "top" } }, h(Blocks, { blocks: cell.blocks, zip })))))));
      }
      const text = h(Runs, { runs: block.runs });
      const mark = block.mark ? h("span", { style: { minWidth: 20, flexShrink: 0, userSelect: "none", WebkitUserSelect: "none" } }, block.mark) : null;
      const style = {
        margin: block.level ? "14px 0 6px" : block.mark === undefined ? "6px 0" : "2px 0", minHeight: "1em", whiteSpace: "pre-wrap", overflowWrap: "anywhere",
        ...(block.level ? { fontSize: SIZES[block.level], fontWeight: 600 } : {}),
        ...(mark ? { display: "flex", gap: 4 } : {}), paddingLeft: (block.depth ?? 0) * 20 || undefined,
      };
      return h(block.level ? `h${block.level}` : "p", { key: i, style }, mark, mark ? h("span", null, text) : text);
    });
  }

  /** Words and slides. `find(text, back)` goes to the next place of a text. */
  function Words({ document: doc, name, tools }) {
    const box = useRef(null);
    const [mine] = useState(() => `df-office-${(viewers += 1)}`);
    const at = useRef({ wanted: "", hits: [], index: -1 });
    useEffect(() => () => void globalThis.CSS?.highlights?.delete(mine), []);
    // Another document has other places.
    useEffect(() => {
      at.current = { wanted: "", hits: [], index: -1 };
      globalThis.CSS?.highlights?.delete(mine);
    }, [doc]);
    tools.current = {
      find(wanted, back) {
        const now = at.current;
        if (now.wanted !== wanted) {
          Object.assign(now, { wanted, index: -1, hits: [...box.current.querySelectorAll("p, h1, h2, h3, h4, h5, h6")].flatMap((block) => placesIn(block, wanted)) });
        }
        const count = now.hits.length;
        if (!count) {
          globalThis.CSS?.highlights?.delete(mine);
          return { at: 0, count };
        }
        now.index = now.index < 0 ? (back ? count - 1 : 0) : (now.index + (back ? count - 1 : 1)) % count;
        const range = now.hits[now.index];
        if (globalThis.CSS?.highlights) CSS.highlights.set(mine, new Highlight(range));
        else {
          const chosen = window.getSelection();
          chosen.removeAllRanges();
          chosen.addRange(range);
        }
        const [place, frame] = [range.getBoundingClientRect(), box.current.getBoundingClientRect()];
        if (place.top < frame.top + 20 || place.bottom > frame.bottom - 20) box.current.scrollTop += place.top - frame.top - frame.height / 3;
        return { at: now.index + 1, count };
      },
      selection() {
        const chosen = window.getSelection();
        return chosen && !chosen.isCollapsed && box.current?.contains(chosen.anchorNode) ? { text: chosen.toString().trim(), name: "" } : null;
      },
    };
    const page = { maxWidth: 820, margin: "0 auto", padding: "16px 24px", fontSize: 13, lineHeight: 1.6 };
    return h("div", { ref: box, role: "document", tabIndex: 0, "aria-label": name, style: { flex: 1, minHeight: 0, overflow: "auto", outline: "none", userSelect: "text", WebkitUserSelect: "text" } },
      h("style", null, `::highlight(${mine}) { background: rgb(255 140 0 / 0.5); }`),
      doc.kind === "word"
        ? h("div", { style: page }, doc.blocks.length ? h(Blocks, { blocks: doc.blocks, zip: doc.zip }) : sdk.t("office.empty"))
        : h("div", { style: page }, doc.slides.map((slide, i) => h("section", { key: i, "aria-label": sdk.t("office.slide", { number: i + 1 }), style: { border: LINE, borderRadius: 8, padding: "12px 20px", margin: "0 0 16px" } },
          h("div", { style: { color: "var(--df-fg-muted)", fontSize: 11, userSelect: "none", WebkitUserSelect: "none" } }, sdk.t("office.slide", { number: i + 1 })),
          slide.title ? h("h2", { style: { fontSize: 18, fontWeight: 600, margin: "4px 0 8px" } }, slide.title) : null,
          h(Blocks, { blocks: slide.blocks, zip: doc.zip }),
          slide.notes ? h("div", { style: { borderTop: LINE, marginTop: 12, paddingTop: 8, color: "var(--df-fg-muted)" } },
            h("div", { style: { fontSize: 11 } }, sdk.t("office.notes")), h("p", { style: { margin: 0, whiteSpace: "pre-wrap" } }, slide.notes)) : null))));
  }

  /** The places of `wanted` in `block`, whatever the case, over the ends of its runs. */
  function placesIn(block, wanted) {
    const nodes = [];
    let text = "";
    const walk = document.createTreeWalker(block, NodeFilter.SHOW_TEXT);
    for (let node = walk.nextNode(); node; node = walk.nextNode()) {
      nodes.push([text.length, node]);
      text += node.data;
    }
    const spot = (offset) => {
      const [from, node] = nodes.findLast(([start]) => start <= offset);
      return [node, Math.min(offset - from, node.length)];
    };
    const found = [];
    const [low, what] = [text.toLowerCase(), wanted.toLowerCase()];
    // Some letters are longer in lower case; their texts are compared as they are.
    const [hay, needle] = low.length === text.length ? [low, what] : [text, wanted];
    for (let i = hay.indexOf(needle); i >= 0; i = hay.indexOf(needle, i + needle.length)) {
      const range = document.createRange();
      range.setStart(...spot(i));
      const [node, end] = spot(i + needle.length - 1);
      range.setEnd(node, end + 1);
      found.push(range);
    }
    return found;
  }

  function Sheets({ document: doc, name, tools, onSelect }) {
    const visible = useMemo(() => doc.sheets.map((sheet, i) => ({ sheet, i })).filter(({ sheet }) => !sheet.hidden), [doc]);
    const [chosen, setChosen] = useState(visible[0]?.i ?? 0);
    const active = doc.sheets[chosen] ? chosen : (visible[0]?.i ?? 0);
    const sheet = doc.sheets[active];
    const box = useRef(null);
    const [view, setView] = useState({ top: 0, left: 0, width: 800, height: 600 });
    const [from, setFrom] = useState([0, 0]);
    const [to, setTo] = useState([0, 0]);
    const at = useRef({ wanted: "", hits: [], index: -1 });
    const goal = useRef(null);
    const lefts = useMemo(() => edges(sheet, 12), [sheet]);
    const rows = Math.max(sheet.count, 30);
    const picked = boxOf(from, to);

    useLayoutEffect(() => {
      const element = box.current;
      const measure = () => element.clientHeight && setView((old) => ({ ...old, width: element.clientWidth, height: element.clientHeight }));
      measure();
      const watch = new ResizeObserver(measure);
      watch.observe(element);
      return () => watch.disconnect();
    }, []);
    useEffect(() => void (at.current = { wanted: "", hits: [], index: -1 }), [doc]);
    const reveal = ([row, column]) => {
      const element = box.current;
      const [top, left] = [row * ROW, lefts[column] ?? 0];
      if (top < element.scrollTop) element.scrollTop = top;
      else if (top + 2 * ROW > element.scrollTop + element.clientHeight) element.scrollTop = top + 2 * ROW - element.clientHeight;
      const right = lefts[column + 1] ?? left;
      if (left < element.scrollLeft) element.scrollLeft = left;
      else if (right + HEAD > element.scrollLeft + element.clientWidth) element.scrollLeft = Math.min(left, right + HEAD - element.clientWidth);
    };
    useLayoutEffect(() => {
      if (!goal.current) return;
      reveal(goal.current);
      goal.current = null;
    });
    const choose = (place, more = false) => {
      goal.current = place;
      if (!more) setFrom(place);
      setTo(place);
      onSelect(true);
    };
    tools.current = {
      find(wanted, back) {
        const now = at.current;
        if (now.wanted !== wanted) Object.assign(now, { wanted, index: -1, hits: findCells(doc.sheets, wanted).filter(([i]) => !doc.sheets[i].hidden) });
        const count = now.hits.length;
        if (!count) return { at: 0, count };
        now.index = now.index < 0 ? (back ? count - 1 : 0) : (now.index + (back ? count - 1 : 1)) % count;
        const [i, row, column] = now.hits[now.index];
        setChosen(i);
        choose([row, column]);
        return { at: now.index + 1, count };
      },
      selection() {
        const text = cellsText(sheet, picked);
        return text.trim() ? { text, name: `${sheet.name} ${nameOf(picked)}` } : null;
      },
    };
    const key = (event) => {
      const step = { ArrowUp: [-1, 0], ArrowDown: [1, 0], ArrowLeft: [0, -1], ArrowRight: [0, 1], PageUp: [-20, 0], PageDown: [20, 0] }[event.key];
      if (!step || event.altKey || event.metaKey || event.ctrlKey) return;
      event.preventDefault();
      choose([between(to[0] + step[0], 0, rows - 1), between(to[1] + step[1], 0, lefts.length - 2)], event.shiftKey);
    };
    const shownRows = [];
    const [first, last] = [Math.max(0, Math.floor(view.top / ROW) - 4), Math.min(rows - 1, Math.ceil((view.top + view.height) / ROW) + 4)];
    const [left, right] = [columnAt(lefts, view.left), columnAt(lefts, view.left + view.width)];
    const head = { position: "sticky", background: "var(--df-surface)", color: "var(--df-fg-muted)", fontSize: 11, textAlign: "center", lineHeight: `${ROW}px`, height: ROW, boxSizing: "border-box", borderRight: LINE, borderBottom: LINE };
    for (let row = first; row <= last; row += 1) {
      const cells = [];
      for (let column = left; column <= right; column += 1) {
        const cell = sheet.rows.get(row)?.get(column);
        const inside = row >= picked[0] && row <= picked[2] && column >= picked[1] && column <= picked[3];
        cells.push(h("div", {
          key: column, role: "gridcell", "aria-colindex": column + 1, "aria-selected": inside, title: cell && cell.text.length > 10 ? cell.text : undefined,
          onMouseDown: (event) => event.button === 0 && choose([row, column], event.shiftKey),
          onMouseEnter: (event) => event.buttons === 1 && setTo([row, column]),
          style: {
            position: "absolute", top: 0, left: HEAD + lefts[column], width: lefts[column + 1] - lefts[column], height: ROW, boxSizing: "border-box", padding: "0 6px", lineHeight: `${ROW - 1}px`,
            overflow: "hidden", whiteSpace: "nowrap", textOverflow: "ellipsis", borderRight: LINE, borderBottom: LINE, textAlign: cell?.number === undefined ? "left" : "right",
            background: inside ? "color-mix(in srgb, var(--df-accent) 18%, transparent)" : undefined,
          },
        }, cell?.text));
      }
      shownRows.push(h("div", { key: row, role: "row", "aria-rowindex": row + 1, style: { position: "absolute", top: ROW + row * ROW, left: 0, width: "100%", height: ROW } },
        h("div", { role: "rowheader", style: { ...head, left: 0, width: HEAD, zIndex: 1 } }, row + 1), cells));
    }
    const current = sheet.rows.get(to[0])?.get(to[1]);
    return h(React.Fragment, null,
      h("div", { style: { display: "flex", alignItems: "center", gap: 8, height: 26, padding: "0 8px", borderBottom: LINE, flexShrink: 0 } },
        h("span", { style: { color: "var(--df-fg-muted)", minWidth: 48, flexShrink: 0 } }, nameOf(picked)),
        h("span", { role: "status", "aria-label": sdk.t("office.content"), style: { overflow: "hidden", whiteSpace: "nowrap", textOverflow: "ellipsis", userSelect: "text", WebkitUserSelect: "text" } }, current?.formula ? `=${current.formula}` : (current?.text ?? "")),
        sheet.cut ? h("span", { style: { marginLeft: "auto", color: "var(--df-warning)", flexShrink: 0 } }, sdk.t("office.cut")) : null),
      h("div", {
        ref: box, role: "grid", tabIndex: 0, "aria-label": `${name} ${sheet.name}`, "aria-rowcount": rows, "aria-colcount": lefts.length - 1, onKeyDown: key,
        onScroll: ({ currentTarget: { scrollTop: top, scrollLeft: side } }) => setView((old) => (old.top === top && old.left === side ? old : { ...old, top, left: side })),
        onCopy: (event) => {
          event.preventDefault();
          event.clipboardData.setData("text/plain", cellsText(sheet, picked));
        },
        style: { flex: 1, minHeight: 0, overflow: "auto", outline: "none", userSelect: "none", WebkitUserSelect: "none" },
      }, h("div", { style: { position: "relative", width: HEAD + lefts.at(-1), height: ROW + rows * ROW } },
        h("div", { role: "row", style: { position: "sticky", top: 0, height: ROW, zIndex: 2 } },
          h("div", { style: { ...head, left: 0, width: HEAD, zIndex: 1 } }),
          Array.from({ length: right - left + 1 }, (_, n) => left + n).map((column) => h("div", { key: column, role: "columnheader", style: { ...head, position: "absolute", top: 0, left: HEAD + lefts[column], width: lefts[column + 1] - lefts[column] } }, lettersOf(column)))),
        shownRows)),
      h("div", { role: "tablist", "aria-label": sdk.t("office.sheets"), style: { display: "flex", gap: 2, padding: "4px 8px", borderTop: LINE, overflowX: "auto", flexShrink: 0 } },
        visible.map(({ sheet: one, i }) => h(ui.Button, {
          key: i, size: "sm", variant: i === active ? "secondary" : "ghost", role: "tab", "aria-selected": i === active, style: { flexShrink: 0 },
          onClick: () => { setChosen(i); choose([0, 0]); },
        }, one.name))));
  }

  return function Viewer({ file }) {
    const [doc, setDoc] = useState(null);
    const [problem, setProblem] = useState(null);
    const [attempt, setAttempt] = useState(0);
    const [wanted, setWanted] = useState("");
    const [found, setFound] = useState(null);
    const [asking, setAsking] = useState(false);
    const [selected, setSelected] = useState(false);
    const root = useRef(null);
    const tools = useRef(null);
    useEffect(() => {
      let live = true;
      setProblem(null);
      // What was shown stays, at its place, until the changed document is read.
      openOffice(file).then(
        (opened) => {
          if (!live) return;
          setDoc(opened);
          setFound(null);
        },
        (reason) => {
          if (!live) return;
          setDoc(null);
          setProblem(why(sdk, reason));
        },
      );
      return () => {
        live = false;
      };
    }, [file, attempt]);
    useEffect(() => {
      if (!doc || doc.kind === "sheets") return;
      const changed = () => setSelected(Boolean(tools.current?.selection()));
      document.addEventListener("selectionchange", changed);
      return () => document.removeEventListener("selectionchange", changed);
    }, [doc]);
    const pick = useCallback((some) => setSelected(some), []);

    if (!doc) {
      return h("div", { style: { display: "flex", flex: 1, alignItems: "center", justifyContent: "center", padding: 24 } },
        problem
          ? h(ui.Empty, { title: problem, action: h(ui.Button, { onClick: () => setAttempt((n) => n + 1) }, sdk.t("office.again")) })
          : h("div", { style: { display: "flex", gap: 8, alignItems: "center" } }, h(ui.Spinner, { label: sdk.t("office.opening") }), sdk.t("office.opening")));
    }
    const look = (back) => {
      if (wanted.trim()) setFound({ wanted, ...tools.current.find(wanted, back) });
    };
    const hand = (given) => {
      setAsking(false);
      if (!sdk.ai?.toAgent?.(given)) ui.toast({ title: sdk.t("office.noAgent"), tone: "warning" });
    };
    const ask = {
      selection() {
        const chosen = tools.current.selection();
        if (chosen) hand({ files: [new File([chosen.text], `${file.name}${chosen.name ? ` (${chosen.name.replace(/[\\/:]/g, "-")})` : ""}.txt`, { type: "text/plain" })] });
        else setAsking(false);
      },
      document: () => hand({ path: file.path }),
    };
    const choice = (label, onClick, disabled = false) =>
      h(ui.Button, { size: "sm", variant: "ghost", disabled, onMouseDown: (event) => event.preventDefault(), onClick, style: { justifyContent: "flex-start" } }, sdk.t(label));
    const note = !found || found.wanted !== wanted ? "" : found.count ? sdk.t("office.found", found) : sdk.t("office.notFound");
    return h("div", {
      ref: root, style: { display: "flex", flexDirection: "column", flex: 1, minHeight: 0, fontSize: 12 },
      onKeyDown: (event) => {
        if ((event.metaKey || event.ctrlKey) && !event.altKey && event.key.toLowerCase() === "f") {
          event.preventDefault();
          event.stopPropagation();
          root.current.querySelector("[data-find] input").select();
        }
      },
    },
    h("div", { role: "toolbar", "aria-label": sdk.t("office.toolbar"), style: { display: "flex", alignItems: "center", gap: 6, padding: "6px 8px", borderBottom: LINE, flexShrink: 0 } },
      h("div", { "data-find": true, style: { width: 200 } }, h(ui.Input, {
        size: "sm", value: wanted, placeholder: sdk.t("office.find"), "aria-label": sdk.t("office.find"), onValueChange: setWanted,
        onKeyDown: (event) => event.key === "Enter" && !event.nativeEvent.isComposing && look(event.shiftKey),
      })),
      h(ui.Button, { size: "sm", variant: "ghost", disabled: !wanted.trim(), onClick: () => look(true) }, sdk.t("office.previous")),
      h(ui.Button, { size: "sm", variant: "ghost", disabled: !wanted.trim(), onClick: () => look(false) }, sdk.t("office.next")),
      h("span", { role: "status", style: { color: "var(--df-fg-muted)", whiteSpace: "nowrap" } }, note),
      h("span", { style: { flex: 1 } }),
      sdk.ai?.toAgent
        ? h(ui.Popover, {
          open: asking, onOpenChange: setAsking, label: sdk.t("office.ask"), placement: "bottom-end",
          content: h("div", { style: { display: "flex", flexDirection: "column", padding: 4 } },
            choice(doc.kind === "sheets" ? "office.askCells" : "office.askSelection", ask.selection, !selected), choice("office.askDocument", ask.document, !textOf(doc, 200))),
        }, h(ui.Button, { size: "sm", variant: "secondary", onMouseDown: (event) => event.preventDefault() }, sdk.t("office.ask")))
        : null),
    doc.kind === "sheets"
      ? doc.sheets.length ? h(Sheets, { document: doc, name: file.name, tools, onSelect: pick }) : h(ui.Empty, { title: sdk.t("office.empty") })
      : h(Words, { document: doc, name: file.name, tools }));
  };
}
