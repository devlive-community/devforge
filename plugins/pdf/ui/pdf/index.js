// The viewer of PDF documents: pages one below the other, drawn as they come into view, with
// their text over them to select and search. A UI module: the host passes its React and
// components, and the file, whose bytes are read in parts.

import { openPdf, why } from "./open.js";
import { GAP, POINT, density, pageAt, placed, stepped } from "./pages.js";
import { clean, find, lettersOf } from "./text.js";

/** The longest side of a page given to the Agent as a picture, in pixels. */
const PICTURE = 1568;

const STYLE = `
.df-pdf-text { position: absolute; inset: 0; overflow: clip; line-height: 1; text-align: initial; transform-origin: 0 0; text-size-adjust: none; -webkit-text-size-adjust: none; --min-font-size: 1; --text-scale-factor: calc(var(--total-scale-factor) * var(--min-font-size)); --min-font-size-inv: calc(1 / var(--min-font-size)); }
.df-pdf-text :is(span, br) { color: transparent; position: absolute; white-space: pre; cursor: text; transform-origin: 0% 0%; user-select: text; -webkit-user-select: text; }
.df-pdf-text > :not(.markedContent), .df-pdf-text .markedContent span:not(.markedContent) { --font-height: 0; --scale-x: 1; --rotate: 0deg; font-size: calc(var(--text-scale-factor) * var(--font-height)); transform: rotate(var(--rotate)) scaleX(var(--scale-x)) scale(var(--min-font-size-inv)); }
.df-pdf-text .markedContent { display: contents; }
.df-pdf-text ::selection { background: rgb(0 90 255 / 0.28); color: transparent; }
.df-pdf-text br::selection { background: transparent; }
`;

const ICONS = {
  contents: ["M4 6h16", "M8 12h12", "M8 18h12", "M4 12v.01", "M4 18v.01"],
  up: ["M12 19V5", "M6 11l6-6 6 6"],
  down: ["M12 5v14", "M6 13l6 6 6-6"],
  smaller: ["M5 12h14"],
  larger: ["M12 5v14", "M5 12h14"],
  fit: ["M4 5v14", "M20 5v14", "M7 12h10", "M10 9l-3 3 3 3", "M14 9l3 3-3 3"],
};

export default function define(sdk) {
  const { React, ui } = sdk;
  const h = React.createElement;
  const { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } = React;
  const LINE = "1px solid var(--df-border)";
  const between = (value, least, most) => Math.max(least, Math.min(most, value));
  const icon = (name) =>
    h("svg", { width: 14, height: 14, viewBox: "0 0 24 24", fill: "none", stroke: "currentColor", strokeWidth: 2, strokeLinecap: "round", strokeLinejoin: "round", "aria-hidden": true },
      ICONS[name].map((d) => h("path", { key: d, d })));
  const act = (name, label, onClick, props = {}) => h(ui.IconButton, { size: "sm", icon: icon(name), label: sdk.t(label), onClick, ...props });

  /** Draws `page` on a new canvas at `scale` (pixels of a point). */
  function drawn(page, scale, canvas = document.createElement("canvas")) {
    const viewport = page.getViewport({ scale });
    canvas.width = Math.max(1, Math.floor(viewport.width));
    canvas.height = Math.max(1, Math.floor(viewport.height));
    return { canvas, task: page.render({ canvas, viewport }) };
  }

  /** One page: its picture, its text over it, what was found in it and its links. */
  function Page({ pdf, number, top, size, scale, hits, current, onSize, onPlace, onError }) {
    const sheet = useRef(null);
    const words = useRef(null);
    const [marks, setMarks] = useState([]);
    const [links, setLinks] = useState([]);
    const [layer, setLayer] = useState(null);
    const [width, height] = [size[0] * scale, size[1] * scale];

    useEffect(() => {
      let live = true;
      let task;
      let text;
      void (async () => {
        try {
          const page = await pdf.doc.getPage(number);
          if (!live) return;
          const natural = page.getViewport({ scale: 1 });
          onSize(number, natural.width, natural.height);
          const viewport = page.getViewport({ scale });
          const made = drawn(page, scale * density(viewport.width, viewport.height, window.devicePixelRatio || 1));
          task = made.task;
          const box = document.createElement("div");
          box.className = "df-pdf-text";
          text = new pdf.pdfjs.TextLayer({ textContentSource: page.streamTextContent(), container: box, viewport });
          // The last picture stays, larger or smaller, until there is the new one.
          await Promise.all([task.promise, text.render()]);
          if (!live) return;
          Object.assign(made.canvas.style, { width: "100%", height: "100%", display: "block" });
          sheet.current?.replaceChildren(made.canvas);
          words.current?.replaceChildren(box);
          setLayer(text);
          const notes = await page.getAnnotations();
          if (!live) return;
          setLinks(notes.filter((note) => note.subtype === "Link" && (note.url || note.dest)).map((note) => {
            const [x1, y1, x2, y2] = viewport.convertToViewportRectangle(note.rect);
            return { url: note.url, dest: note.dest, left: Math.min(x1, x2) / scale, top: Math.min(y1, y2) / scale, width: Math.abs(x2 - x1) / scale, height: Math.abs(y2 - y1) / scale };
          }));
        } catch (reason) {
          if (live && reason?.name !== "RenderingCancelledException" && reason?.name !== "AbortException") onError(reason);
        }
      })();
      return () => {
        live = false;
        task?.cancel();
        text?.cancel();
      };
    }, [pdf, number, scale]);

    // What was found, over the letters it is made of.
    useLayoutEffect(() => {
      const from = words.current?.getBoundingClientRect();
      if (!layer || !from || !hits.length) return setMarks([]);
      const letters = (piece, at, end) => {
        const node = layer.textDivs[piece]?.firstChild;
        return node ? [node, Math.min(at + (end ? 1 : 0), node.length)] : null;
      };
      setMarks(hits.flatMap((hit, i) => {
        const [start, stop] = [letters(...hit.from, false), letters(...hit.to, true)];
        if (!start || !stop) return [];
        const range = document.createRange();
        range.setStart(...start);
        range.setEnd(...stop);
        return [...range.getClientRects()].filter((r) => r.width > 0).map((r) => ({ hit: i, left: (r.left - from.left) / scale, top: (r.top - from.top) / scale, width: r.width / scale, height: r.height / scale }));
      }));
    }, [layer, hits]);

    const at = (box) => ({ position: "absolute", left: box.left * scale, top: box.top * scale, width: box.width * scale, height: box.height * scale });
    return h("div", {
      role: "img", "aria-roledescription": sdk.t("pdf.page"), "aria-label": sdk.t("pdf.pageLabel", { page: number }), "data-page": number,
      style: { position: "absolute", top, left: "50%", transform: "translateX(-50%)", width, height, background: "#fff", boxShadow: "0 1px 4px rgb(0 0 0 / 0.3)", "--total-scale-factor": scale, "--scale-round-x": "1px", "--scale-round-y": "1px" },
    },
    h("div", { ref: sheet, style: { position: "absolute", inset: 0 } }),
    marks.map((mark, i) => h("div", { key: i, "data-hit": mark.hit === current ? "current" : "other", style: { ...at(mark), background: mark.hit === current ? "rgb(255 140 0 / 0.5)" : "rgb(255 220 0 / 0.4)" } })),
    h("div", { ref: words, style: { position: "absolute", inset: 0 } }),
    links.map((link, i) => h("a", { key: i, title: link.url, onClick: () => (link.url ? void sdk.openUrl(link.url) : void onPlace(link.dest)), style: { ...at(link), cursor: "pointer" } })));
  }

  /** The contents of a document, as deep as they go. */
  function Contents({ entries, onPlace, depth = 0 }) {
    return h("ul", { style: { listStyle: "none", margin: 0, padding: 0 } }, entries.map((entry, i) =>
      h("li", { key: i },
        h("button", {
          type: "button", title: entry.title, onClick: () => void onPlace(entry.dest),
          style: { display: "block", width: "100%", padding: `3px 8px 3px ${8 + depth * 12}px`, textAlign: "left", overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap", background: "none", border: 0, color: "var(--df-fg)", cursor: "pointer" },
        }, clean(entry.title)),
        entry.items?.length ? h(Contents, { entries: entry.items, onPlace, depth: depth + 1 }) : null)));
  }

  function Password({ wrong, onGive }) {
    const [text, setText] = useState("");
    const box = useRef(null);
    useEffect(() => {
      setText("");
      box.current?.querySelector("input")?.focus();
    }, [wrong]);
    return h("form", { ref: box, onSubmit: (event) => { event.preventDefault(); if (text) onGive(text); }, style: { display: "flex", flexDirection: "column", gap: 8, width: 260 } },
      h("p", { style: { margin: 0 } }, sdk.t("pdf.locked")),
      h(ui.Input, { type: "password", value: text, invalid: wrong > 0, "aria-label": sdk.t("pdf.password"), placeholder: sdk.t("pdf.password"), onValueChange: setText }),
      wrong > 0 ? h("p", { role: "alert", style: { margin: 0, color: "var(--df-danger)" } }, sdk.t("pdf.wrongPassword")) : null,
      h(ui.Button, { type: "submit", disabled: !text }, sdk.t("pdf.unlock")));
  }

  function Pages({ pdf, file, kept }) {
    const { doc } = pdf;
    const count = doc.numPages;
    const root = useRef(null);
    const box = useRef(null);
    const [sizes, setSizes] = useState(pdf.sizes);
    const [view, setView] = useState({ top: 0, width: 800, height: 600 });
    /** As large as the window is wide, or a share of the real size. */
    const [zoom, setZoom] = useState(kept.zoom ?? "fit");
    const [outline, setOutline] = useState([]);
    const [listed, setListed] = useState(kept.listed ?? false);
    const [error, setError] = useState(null);
    const [typed, setTyped] = useState(null);
    const [wanted, setWanted] = useState(kept.wanted ?? "");
    /** What was searched last, all it found as `{page, hit}`, and which is shown. */
    const [search, setSearch] = useState(null);
    const [busy, setBusy] = useState(false);
    const [asking, setAsking] = useState(false);
    const [selected, setSelected] = useState(false);
    const letters = useRef(new Map());
    const turn = useRef(0);

    const widest = useMemo(() => sizes.reduce((most, [wide]) => Math.max(most, wide), 1), [sizes]);
    const scale = zoom === "fit" ? between((view.width - 2 * GAP) / widest, 0.1, 6) : zoom * POINT;
    const { tops, height } = useMemo(() => placed(sizes, scale), [sizes, scale]);
    const page = pageAt(tops, view.top + view.height / 3);

    // The place looked at stays as pages turn out larger or the zoom changes.
    const anchor = useRef(kept.anchor && kept.anchor.page < count ? kept.anchor : null);
    // For the document as it is after it changed on disk.
    Object.assign(kept, { zoom, listed, wanted });
    const keep = (top) => {
      const first = pageAt(tops, top);
      kept.anchor = anchor.current = { page: first, share: (top - tops[first]) / (sizes[first][1] * scale) };
    };
    useLayoutEffect(() => {
      if (!anchor.current) return;
      const { page: first, share } = anchor.current;
      const top = Math.max(0, tops[first] + share * sizes[first][1] * scale);
      if (Math.abs(box.current.scrollTop - top) > 1) box.current.scrollTop = top;
    }, [tops]);
    useLayoutEffect(() => {
      const element = box.current;
      // Nothing is measured while the tab is hidden.
      const measure = () => element.clientHeight && setView((old) => ({ ...old, width: element.clientWidth, height: element.clientHeight }));
      measure();
      const watch = new ResizeObserver(measure);
      watch.observe(element);
      return () => watch.disconnect();
    }, []);
    useEffect(() => {
      let live = true;
      doc.getOutline().then((found) => live && setOutline(found ?? []), () => {});
      pdf.broken.catch((reason) => live && setError(why(sdk, reason)));
      return () => {
        live = false;
        turn.current += 1;
      };
    }, [pdf]);

    const go = useCallback((number, down = 0) => {
      const index = between(number, 1, count) - 1;
      box.current.scrollTop = Math.max(0, tops[index] - GAP + down * scale);
    }, [count, tops, scale]);
    /** Goes where a link or an entry of the contents points. */
    const place = async (dest) => {
      try {
        const found = typeof dest === "string" ? await doc.getDestination(dest) : dest;
        if (!Array.isArray(found)) return;
        const index = typeof found[0] === "number" ? found[0] : await doc.getPageIndex(found[0]);
        const target = (await doc.getPage(index + 1)).getViewport({ scale: 1 });
        const up = found[1]?.name === "XYZ" ? found[3] : found[1]?.name === "FitH" ? found[2] : null;
        go(index + 1, typeof up === "number" ? Math.max(0, target.convertToViewportPoint(0, up)[1]) : 0);
      } catch (reason) {
        setError(why(sdk, reason));
      }
    };

    const show = (found, at) => {
      setSearch({ ...found, at });
      const { page: number, hit } = found.hits[at];
      void doc.getPage(number).then((one) => one.getTextContent()).then(({ items }) => {
        const item = items.filter((one) => typeof one.str === "string")[hit.from[0]];
        const y = pdf.sizes.length && item ? sizes[number - 1][1] - item.transform[5] : 0;
        const [top, bottom] = [tops[number - 1] + y * scale, box.current.scrollTop + box.current.clientHeight];
        if (top < box.current.scrollTop + 40 || top > bottom - 20) go(number, Math.max(0, y - view.height / scale / 3));
      });
    };
    const look = async (back) => {
      if (!wanted.trim()) return setSearch(null);
      if (search?.wanted === wanted && !busy) {
        if (search.hits.length) show(search, (search.at + (back ? search.hits.length - 1 : 1)) % search.hits.length);
        return;
      }
      const now = (turn.current += 1);
      setBusy(true);
      const hits = [];
      try {
        for (let number = 1; number <= count; number += 1) {
          if (!letters.current.has(number)) {
            if (number % 20 === 1) setSearch({ wanted: null, hits: [], at: 0, page: number });
            const one = await doc.getPage(number);
            letters.current.set(number, lettersOf((await one.getTextContent()).items));
          }
          if (now !== turn.current) return;
          for (const hit of find(letters.current.get(number), wanted)) hits.push({ page: number, hit });
        }
        const found = { wanted, hits, at: 0 };
        // The first from the page shown on.
        const next = hits.findIndex((one) => one.page >= page + 1);
        if (hits.length) show(found, Math.max(0, next));
        else setSearch(found);
      } catch (reason) {
        if (now === turn.current) setError(why(sdk, reason));
      } finally {
        if (now === turn.current) setBusy(false);
      }
    };
    const byPage = useMemo(() => {
      const all = new Map();
      search?.hits.forEach(({ page: number, hit }) => all.set(number, [...(all.get(number) ?? []), hit]));
      return all;
    }, [search?.hits]);
    const shown = search?.hits[search.at];

    // The text selected in the document, and the page it starts on.
    const selection = () => {
      const chosen = window.getSelection();
      if (!chosen || chosen.isCollapsed || !box.current?.contains(chosen.anchorNode)) return null;
      const first = chosen.getRangeAt(0).startContainer;
      const number = Number((first.nodeType === 1 ? first : first.parentElement)?.closest("[data-page]")?.dataset.page) || page + 1;
      const text = clean(chosen.toString()).trim();
      return text ? { text, number } : null;
    };
    useEffect(() => {
      const changed = () => setSelected(selection() !== null);
      document.addEventListener("selectionchange", changed);
      return () => document.removeEventListener("selectionchange", changed);
    });

    const hand = (given) => {
      setAsking(false);
      if (sdk.ai?.toAgent?.(given)) return;
      ui.toast({ title: sdk.t("pdf.noAgent"), tone: "warning" });
    };
    const ask = {
      selection() {
        const chosen = selection();
        if (chosen) hand({ files: [new File([chosen.text], `${file.name} (${chosen.number}).txt`, { type: "text/plain" })] });
      },
      async page() {
        try {
          const one = await doc.getPage(page + 1);
          const { width, height: tall } = one.getViewport({ scale: 1 });
          const { canvas, task } = drawn(one, PICTURE / Math.max(width, tall));
          await task.promise;
          const picture = await new Promise((done) => canvas.toBlob(done, "image/png"));
          hand({ files: [new File([picture], `${file.name} (${page + 1}).png`, { type: "image/png" })] });
        } catch (reason) {
          setAsking(false);
          setError(why(sdk, reason));
        }
      },
      document() {
        hand({ path: file.path });
      },
    };
    const choice = (label, onClick, disabled = false) =>
      h(ui.Button, { key: label, size: "sm", variant: "ghost", disabled, onMouseDown: (event) => event.preventDefault(), onClick, style: { justifyContent: "flex-start" } }, sdk.t(label));

    const first = pageAt(tops, view.top - 200);
    const last = pageAt(tops, view.top + view.height + 200);
    const drawnPages = [];
    for (let index = first; index <= last; index += 1) {
      const hits = byPage.get(index + 1) ?? NONE;
      drawnPages.push(h(Page, {
        key: index, pdf, number: index + 1, top: tops[index], size: sizes[index], scale, hits, current: shown?.page === index + 1 ? hits.indexOf(shown.hit) : -1,
        onSize: (number, wide, tall) => setSizes((old) => (old[number - 1][0] === wide && old[number - 1][1] === tall ? old : old.map((one, i) => (i === number - 1 ? [wide, tall] : one)))),
        onPlace: place, onError: (reason) => setError(why(sdk, reason)),
      }));
    }
    const zoomed = scale / POINT;
    const turnTo = () => {
      const number = Number.parseInt(typed ?? "", 10);
      if (number >= 1) go(number);
      setTyped(null);
    };
    const note = busy ? sdk.t("pdf.searching", { page: search?.page ?? 1 }) : !search || search.wanted !== wanted ? "" : search.hits.length ? sdk.t("pdf.found", { at: search.at + 1, count: search.hits.length }) : sdk.t("pdf.notFound");

    return h("div", {
      ref: root,
      onKeyDown: (event) => {
        if ((event.metaKey || event.ctrlKey) && !event.altKey && event.key.toLowerCase() === "f") {
          event.preventDefault();
          event.stopPropagation();
          root.current.querySelector("[data-find] input").select();
        }
      },
      style: { display: "flex", flexDirection: "column", flex: 1, minHeight: 0, fontSize: 12 },
    },
    h("style", null, STYLE),
    h("div", { role: "toolbar", "aria-label": sdk.t("pdf.toolbar"), style: { display: "flex", flexWrap: "wrap", alignItems: "center", gap: 4, padding: "6px 8px", borderBottom: LINE } },
      outline.length ? act("contents", "pdf.contents", () => setListed(!listed), { active: listed, "aria-pressed": listed }) : null,
      act("up", "pdf.previousPage", () => go(page), { disabled: page === 0 }),
      act("down", "pdf.nextPage", () => go(page + 2), { disabled: page >= count - 1 }),
      h("div", { style: { width: 48 } }, h(ui.Input, { size: "sm", value: typed ?? String(page + 1), "aria-label": sdk.t("pdf.page"), onValueChange: setTyped, onBlur: turnTo, onKeyDown: (event) => event.key === "Enter" && turnTo() })),
      h("span", { style: { color: "var(--df-fg-muted)", marginRight: 8 } }, sdk.t("pdf.pages", { count })),
      act("smaller", "pdf.smaller", () => setZoom(stepped(zoomed, false))),
      h("span", { style: { width: 40, textAlign: "center", color: "var(--df-fg-muted)" } }, `${Math.round(zoomed * 100)}%`),
      act("larger", "pdf.larger", () => setZoom(stepped(zoomed, true))),
      act("fit", "pdf.fit", () => setZoom("fit"), { active: zoom === "fit", "aria-pressed": zoom === "fit" }),
      h("div", { "data-find": true, style: { width: 180, marginLeft: 8 } }, h(ui.Input, {
        size: "sm", value: wanted, placeholder: sdk.t("pdf.find"), "aria-label": sdk.t("pdf.find"), onValueChange: setWanted,
        onKeyDown: (event) => event.key === "Enter" && !event.nativeEvent.isComposing && void look(event.shiftKey),
      })),
      act("up", "pdf.previous", () => void look(true), { disabled: !wanted.trim() }),
      act("down", "pdf.next", () => void look(false), { disabled: !wanted.trim() }),
      h("span", { role: "status", style: { display: "flex", alignItems: "center", gap: 6, color: "var(--df-fg-muted)", whiteSpace: "nowrap" } }, busy ? h(ui.Spinner, { className: "size-3.5" }) : null, note),
      h("span", { style: { flex: 1 } }),
      sdk.ai?.toAgent
        ? h(ui.Popover, {
          open: asking, onOpenChange: setAsking, label: sdk.t("pdf.ask"), placement: "bottom-end",
          content: h("div", { style: { display: "flex", flexDirection: "column", padding: 4 } },
            choice("pdf.askSelection", ask.selection, !selected), choice("pdf.askPage", () => void ask.page()), choice("pdf.askDocument", ask.document)),
        }, h(ui.Button, { size: "sm", variant: "secondary", onMouseDown: (event) => event.preventDefault() }, sdk.t("pdf.ask")))
        : null),
    error ? h(ui.Banner, { tone: "danger", closeLabel: sdk.t("pdf.again"), onClose: () => setError(null) }, error) : null,
    h("div", { style: { display: "flex", flex: 1, minHeight: 0 } },
      listed ? h("nav", { "aria-label": sdk.t("pdf.contents"), style: { width: 220, flexShrink: 0, overflow: "auto", borderRight: LINE, padding: "4px 0" } }, h(Contents, { entries: outline, onPlace: place })) : null,
      h("div", {
        ref: box, role: "document", tabIndex: 0, "aria-label": file.name,
        onScroll: (event) => {
          const top = event.currentTarget.scrollTop;
          keep(top);
          setView((old) => (old.top === top ? old : { ...old, top }));
        },
        onCopy: (event) => {
          const chosen = selection();
          if (!chosen) return;
          event.preventDefault();
          event.clipboardData.setData("text/plain", chosen.text);
        },
        style: { flex: 1, minWidth: 0, overflow: "auto", outline: "none", background: "var(--df-bg)" },
      }, h("div", { style: { position: "relative", height, minWidth: widest * scale + 2 * GAP } }, drawnPages))));
  }
  const NONE = [];
  let turns = 0;

  return function Viewer({ file }) {
    const [pdf, setPdf] = useState(null);
    const [problem, setProblem] = useState(null);
    const [asked, setAsked] = useState(null);
    const [attempt, setAttempt] = useState(0);
    /** Where the user is in the document, and the password given, while the tab is open. */
    const kept = useRef({}).current;
    useEffect(() => {
      let live = true;
      let wrong = 0;
      setProblem(null);
      // What was shown stays until the changed document is open.
      openPdf(file, (again) => new Promise((give) => {
        if (!again && kept.password) return give(kept.password);
        wrong += again ? 1 : 0;
        if (live) setAsked({ wrong, give: (password) => give((kept.password = password)) });
        else give(null);
      })).then(async (opened) => {
        let shown = false;
        try {
          if (!live) return;
          setAsked(null);
          const { width, height } = (await opened.doc.getPage(1)).getViewport({ scale: 1 });
          if (!live) return;
          shown = true;
          setPdf({ ...opened, turn: `${++turns}`, sizes: Array.from({ length: opened.doc.numPages }, () => [width, height]) });
        } finally {
          if (!shown) opened.close();
        }
      }).catch((reason) => {
        if (!live) return;
        setAsked(null);
        setPdf(null);
        setProblem(why(sdk, reason));
      });
      return () => {
        live = false;
      };
    }, [file, attempt]);
    useEffect(() => () => pdf?.close(), [pdf]);
    if (pdf && !asked) return h(Pages, { key: pdf.turn, pdf, file, kept });
    return h("div", { style: { display: "flex", flex: 1, alignItems: "center", justifyContent: "center", padding: 24 } },
      problem
        ? h(ui.Empty, { title: problem, action: h(ui.Button, { onClick: () => setAttempt((n) => n + 1) }, sdk.t("pdf.again")) })
        : asked
          ? h(Password, { wrong: asked.wrong, onGive: asked.give })
          : h("div", { style: { display: "flex", gap: 8, alignItems: "center" } }, h(ui.Spinner, { label: sdk.t("pdf.opening") }), sdk.t("pdf.opening")));
  };
}
