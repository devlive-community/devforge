// The viewer of files that are not text: their bytes as hexadecimal digits and as characters. A
// UI module: the host passes its React and components, and the file, whose bytes are read in
// parts as they come into view.

import { PER_ROW, asHex, asText, hex, offsetText, parseOffset, pattern, printable, scale, search, values } from "./bytes.js";

const ROW = 20;
const PART = 64 * 1024;
/** Parts kept; the ones looked at longest ago go first. */
const KEPT = 64;
/** The most bytes copied at once. */
const COPIED = 1024 * 1024;

export default function define(sdk) {
  const { React, ui } = sdk;
  const h = React.createElement;
  const { useCallback, useEffect, useLayoutEffect, useMemo, useReducer, useRef, useState } = React;
  const LINE = "1px solid var(--df-border)";
  const between = (value, least, most) => Math.max(least, Math.min(most, value));

  /** The parts of the file read so far. */
  function useParts(file, changed, failed) {
    return useMemo(() => {
      const parts = new Map();
      const get = (index) => {
        const known = parts.get(index);
        if (known) {
          parts.delete(index);
          parts.set(index, known);
          return known.bytes;
        }
        const part = { bytes: null };
        parts.set(index, part);
        if (parts.size > KEPT) parts.delete(parts.keys().next().value);
        file.bytes(index * PART, PART).then(
          (bytes) => {
            part.bytes = bytes;
            changed();
          },
          (reason) => {
            parts.delete(index);
            failed(reason);
          },
        );
        return null;
      };
      /** The byte at `offset`; undefined while it is read. */
      return (offset) => get(Math.floor(offset / PART))?.[offset % PART];
    }, [file]);
  }

  return function Viewer({ file }) {
    const { size } = file;
    const rows = Math.max(1, Math.ceil(size / PER_ROW));
    const [, redraw] = useReducer((n) => n + 1, 0);
    const [error, setError] = useState(null);
    const byteAt = useParts(file, redraw, (reason) => setError((reason?.message ?? String(reason))));
    const box = useRef(null);
    const [height, setHeight] = useState(400);
    const [top, setTop] = useState(0);
    const placed = useRef(null);
    const [chosen, setChosen] = useState({ anchor: 0, cursor: 0 });
    const [little, setLittle] = useState(true);
    const [target, setTarget] = useState("");
    const [wrong, setWrong] = useState(false);
    const [kind, setKind] = useState("text");
    const [wanted, setWanted] = useState("");
    const [looking, setLooking] = useState(null);
    const [note, setNote] = useState("");
    const run = useRef(0);
    const [here, setHere] = useState([]);
    const at = useMemo(() => scale(rows, ROW, height), [rows, height]);
    const from = Math.min(chosen.anchor, chosen.cursor);
    const to = Math.max(chosen.anchor, chosen.cursor);

    useLayoutEffect(() => {
      const element = box.current;
      const measure = () => element.clientHeight && setHeight(element.clientHeight);
      measure();
      const watch = new ResizeObserver(measure);
      watch.observe(element);
      return () => watch.disconnect();
    }, []);
    useEffect(() => () => void (run.current += 1), []);

    const show = useCallback((row) => {
      const next = between(row, 0, at.most);
      const element = box.current;
      element.scrollTop = at.topOf(next);
      placed.current = element.scrollTop;
      setTop(next);
    }, [at]);
    /** Puts the cursor at `offset` and brings it into view. */
    const go = useCallback((offset, extend = false, length = 1) => {
      if (size === 0) return;
      const cursor = between(offset, 0, size - 1);
      setChosen((old) => ({ anchor: extend ? old.anchor : cursor, cursor: extend ? cursor : Math.min(size - 1, cursor + length - 1) }));
      const row = Math.floor(cursor / PER_ROW);
      const seen = Math.floor(height / ROW);
      if (row < top) show(row);
      else if (row >= top + seen) show(length > 1 || extend === null ? row - Math.floor(seen / 2) : row - seen + 1);
    }, [size, height, top, show]);

    // In a large file one step of the scroll bar is many rows, so the wheel moves by rows itself.
    useEffect(() => {
      const element = box.current;
      if (!at.scaled) return undefined;
      let rest = 0;
      const wheel = (event) => {
        event.preventDefault();
        rest += event.deltaMode === 1 ? event.deltaY : event.deltaY / ROW;
        const whole = Math.trunc(rest);
        rest -= whole;
        if (whole) setTop((old) => {
          const next = between(old + whole, 0, at.most);
          element.scrollTop = at.topOf(next);
          placed.current = element.scrollTop;
          return next;
        });
      };
      element.addEventListener("wheel", wheel, { passive: false });
      return () => element.removeEventListener("wheel", wheel);
    }, [at]);

    // The values at the cursor.
    useEffect(() => {
      let live = true;
      if (size > 0) file.bytes(from, 8).then((bytes) => live && setHere(values(bytes, little)), (reason) => live && setError((reason?.message ?? String(reason))));
      return () => {
        live = false;
      };
    }, [file, from, little]);

    const find = async (back) => {
      const bytes = pattern(wanted, kind === "hex");
      if (!bytes) {
        setNote(sdk.t("hex.notHex"));
        return;
      }
      const turn = (run.current += 1);
      setNote("");
      setLooking(0);
      try {
        const found = await search({
          size, wanted: bytes, from, back, read: (offset, length) => file.bytes(offset, length),
          step: (share) => {
            if (turn !== run.current) return false;
            setLooking(share);
            return true;
          },
        });
        if (turn !== run.current) return;
        if (found === -1) setNote(sdk.t("hex.notFound"));
        else if (found !== null) go(found, false, bytes.length);
      } catch (reason) {
        if (turn === run.current) setError((reason?.message ?? String(reason)));
      }
      if (turn === run.current) setLooking(null);
    };
    const stop = () => {
      run.current += 1;
      setLooking(null);
    };
    const jump = () => {
      const offset = parseOffset(target);
      const bad = offset === null || offset >= size;
      setWrong(bad);
      if (!bad) go(offset, null);
    };

    const copied = async (write) => {
      const length = Math.min(to - from + 1, COPIED);
      const parts = [];
      for (let done = 0; done < length; done += PART) parts.push(...(await file.bytes(from + done, Math.min(PART, length - done))));
      return write(Uint8Array.from(parts));
    };
    const copy = async (write) => {
      try {
        await navigator.clipboard.writeText(await copied(write));
        ui.toast({ title: sdk.t("hex.copied", { count: Math.min(to - from + 1, COPIED) }), tone: "success" });
      } catch (reason) {
        ui.toast({ title: (reason?.message ?? String(reason)), tone: "danger" });
      }
    };

    const seen = Math.floor(height / ROW);
    const keyDown = (event) => {
      const { cursor } = chosen;
      const command = event.metaKey || event.ctrlKey;
      const next = {
        ArrowLeft: cursor - 1, ArrowRight: cursor + 1, ArrowUp: cursor - PER_ROW, ArrowDown: cursor + PER_ROW,
        PageUp: cursor - seen * PER_ROW, PageDown: cursor + seen * PER_ROW,
        Home: command ? 0 : cursor - (cursor % PER_ROW), End: command ? size - 1 : cursor - (cursor % PER_ROW) + PER_ROW - 1,
      }[event.key];
      if (next === undefined || event.altKey) return;
      event.preventDefault();
      // Up from the first row and down from the last stay in their column.
      if ((event.key === "ArrowUp" && next < 0) || (event.key === "ArrowDown" && next >= size)) return;
      go(next, event.shiftKey);
    };
    const offsetOf = (event) => {
      const cell = event.target.closest?.("[data-at]");
      return cell ? Number(cell.dataset.at) : null;
    };
    const dragging = useRef(false);
    useEffect(() => {
      const up = () => (dragging.current = false);
      window.addEventListener("pointerup", up);
      return () => window.removeEventListener("pointerup", up);
    }, []);

    const lines = [];
    for (let row = top; row < Math.min(rows, top + seen + 2); row += 1) {
      const start = row * PER_ROW;
      const digits = [];
      const signs = [];
      for (let column = 0; column < PER_ROW; column += 1) {
        const offset = start + column;
        if (offset >= size) break;
        const byte = byteAt(offset);
        const on = offset >= from && offset <= to;
        const style = { background: on ? "var(--df-primary)" : undefined, color: on ? "var(--df-fg-on-primary)" : byte === 0 ? "var(--df-fg-subtle)" : undefined };
        digits.push(h("span", { key: column, "data-at": offset, style: { ...style, display: "inline-block", width: "3ch", textAlign: "center", marginLeft: column === 8 ? "1ch" : 0 } }, byte === undefined ? "  " : hex(byte)));
        signs.push(h("span", { key: column, "data-at": offset, style: { ...style, display: "inline-block", width: "1ch" } }, byte === undefined ? " " : printable(byte)));
      }
      lines.push(
        h("div", { key: row, role: "row", "aria-rowindex": row + 1, style: { display: "flex", height: ROW, lineHeight: `${ROW}px`, whiteSpace: "pre" } },
          h("span", { role: "rowheader", style: { padding: "0 2ch 0 1ch", color: "var(--df-fg-subtle)" } }, offsetText(start, size)),
          h("span", { role: "gridcell", style: { width: `${PER_ROW * 3 + 1}ch`, flexShrink: 0 } }, digits),
          h("span", { role: "gridcell", style: { marginLeft: "2ch" } }, signs)),
      );
    }

    const count = to - from + 1;
    return h("div", { style: { display: "flex", flexDirection: "column", flex: 1, minHeight: 0, fontSize: 12 } },
      h("div", { role: "toolbar", "aria-label": sdk.t("hex.toolbar"), style: { display: "flex", flexWrap: "wrap", alignItems: "center", gap: 6, padding: "6px 8px", borderBottom: LINE } },
        h("div", { style: { width: 130 } }, h(ui.Input, { size: "sm", value: target, invalid: wrong, placeholder: sdk.t("hex.goTo"), "aria-label": sdk.t("hex.goTo"), onValueChange: (value) => { setTarget(value); setWrong(false); }, onKeyDown: (event) => event.key === "Enter" && jump() })),
        h("div", { style: { width: 110 } }, h(ui.Select, { size: "sm", value: kind, "aria-label": sdk.t("hex.kind"), onValueChange: setKind, options: [{ value: "text", label: sdk.t("hex.text") }, { value: "hex", label: sdk.t("hex.bytes") }] })),
        h("div", { style: { width: 200 } }, h(ui.Input, { size: "sm", value: wanted, placeholder: sdk.t(kind === "hex" ? "hex.findBytes" : "hex.findText"), "aria-label": sdk.t("hex.find"), onValueChange: (value) => { setWanted(value); setNote(""); }, onKeyDown: (event) => event.key === "Enter" && void find(event.shiftKey) })),
        h(ui.Button, { size: "sm", disabled: !wanted || looking !== null, onClick: () => void find(true) }, sdk.t("hex.previous")),
        h(ui.Button, { size: "sm", disabled: !wanted || looking !== null, onClick: () => void find(false) }, sdk.t("hex.next")),
        looking !== null ? h(ui.Button, { size: "sm", variant: "ghost", onClick: stop }, sdk.t("hex.stop", { percent: Math.round(looking * 100) })) : null,
        h("span", { role: "status", style: { color: "var(--df-fg-muted)" } }, note),
        h("span", { style: { flex: 1 } }),
        h(ui.Button, { size: "sm", disabled: size === 0, onClick: () => void copy(asHex) }, sdk.t("hex.copyHex")),
        h(ui.Button, { size: "sm", disabled: size === 0, onClick: () => void copy(asText) }, sdk.t("hex.copyText"))),
      error ? h(ui.Banner, { tone: "danger", closeLabel: sdk.t("hex.close"), onClose: () => setError(null) }, error) : null,
      h("div", { style: { display: "flex", flex: 1, minHeight: 0 } },
        h("div", {
          ref: box, role: "grid", tabIndex: 0, "aria-label": file.name, "aria-rowcount": rows, onKeyDown: keyDown,
          onScroll: (event) => {
            const now = event.currentTarget.scrollTop;
            if (now === placed.current) return;
            placed.current = null;
            setTop(at.rowAt(now));
          },
          onPointerDown: (event) => {
            const offset = event.button === 0 ? offsetOf(event) : null;
            if (offset === null) return;
            dragging.current = true;
            setChosen((old) => ({ anchor: event.shiftKey ? old.anchor : offset, cursor: offset }));
          },
          onPointerMove: (event) => {
            const offset = dragging.current ? offsetOf(event) : null;
            if (offset !== null) setChosen((old) => (old.cursor === offset ? old : { ...old, cursor: offset }));
          },
          style: { flex: 1, minWidth: 0, overflow: "auto", outline: "none", userSelect: "none", WebkitUserSelect: "none", cursor: "default", fontFamily: "var(--font-mono)", fontSize: 13 },
        },
        h("div", { style: { position: "relative", height: at.height, minWidth: "82ch" } },
          h("div", { style: { position: "sticky", top: 0, height: 0 } }, h("div", { style: { height, overflow: "hidden" } }, lines)))),
        h("aside", { "aria-label": sdk.t("hex.values"), style: { width: 220, flexShrink: 0, overflow: "auto", borderLeft: LINE, padding: 8 } },
          h(ui.Select, { size: "sm", value: little ? "little" : "big", "aria-label": sdk.t("hex.order"), onValueChange: (value) => setLittle(value === "little"), options: [{ value: "little", label: sdk.t("hex.little") }, { value: "big", label: sdk.t("hex.big") }] }),
          h("dl", { style: { display: "grid", gridTemplateColumns: "auto 1fr", gap: "4px 10px", margin: "8px 0 0" } },
            here.flatMap(([name, value]) => [
              h("dt", { key: name, style: { color: "var(--df-fg-muted)" } }, name),
              h("dd", { key: `${name}=`, title: value, style: { margin: 0, textAlign: "right", fontFamily: "var(--font-mono)", overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" } }, value),
            ])))),
      h("div", { style: { display: "flex", gap: 16, padding: "3px 8px", borderTop: LINE, color: "var(--df-fg-muted)" } },
        h("span", null, sdk.t("hex.size", { size })),
        size > 0 ? h("span", null, sdk.t("hex.at", { hex: `0x${from.toString(16).toUpperCase()}`, offset: from })) : null,
        count > 1 ? h("span", null, sdk.t("hex.chosen", { count })) : null));
  };
}
