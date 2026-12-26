// What cells printed and displayed. HTML is shown in a frame that runs no scripts.

import { joined, shown } from "./document.js";

/** How much of a long text is shown at first: its end. */
const SHOWN = 20_000;
/** Scripts would not run; left out, the browser does not complain of each. */
const withoutScripts = (html) => html.replace(/<script\b[\s\S]*?(<\/script\s*>|$)/gi, "");
/** How high an output is before it scrolls. */
const HIGHEST = 480;

export function outputs(sdk) {
  const { React, ui } = sdk;
  const h = React.createElement;
  const { memo, useEffect, useMemo, useRef, useState } = React;

  const TEXT = { margin: 0, padding: "4px 8px", maxHeight: HIGHEST, overflow: "auto", fontFamily: "var(--font-mono)", fontSize: 12, lineHeight: "18px", whiteSpace: "pre-wrap", overflowWrap: "anywhere", userSelect: "text" };

  function Text({ text, bad }) {
    const [all, setAll] = useState(false);
    const long = text.length > SHOWN && !all;
    const from = long ? text.indexOf("\n", text.length - SHOWN) + 1 || text.length - SHOWN : 0;
    return h(
      React.Fragment,
      null,
      long && h("div", { style: { padding: "4px 8px" } }, h(ui.Button, { size: "sm", variant: "ghost", onClick: () => setAll(true) }, sdk.t("output.showAll"))),
      h("div", { style: { ...TEXT, ...(bad ? { background: "color-mix(in srgb, var(--df-danger) 8%, transparent)" } : {}) } }, h(ui.ConsoleText, { text: text.slice(from).replace(/\n$/, "") })),
    );
  }

  /** The page's colors, for a document of its own; changes with the theme. */
  function useColors() {
    const read = () => {
      const style = getComputedStyle(document.documentElement);
      return ["--df-fg", "--df-border", "--df-hover", "--df-info"].map((name) => `${name}:${style.getPropertyValue(name)}`).join(";");
    };
    const [colors, setColors] = useState(read);
    useEffect(() => {
      const observer = new MutationObserver(() => setColors(read()));
      observer.observe(document.documentElement, { attributes: true });
      return () => observer.disconnect();
    }, []);
    return colors;
  }

  function Html({ html }) {
    const frame = useRef(null);
    const [height, setHeight] = useState(24);
    const colors = useColors();
    const page = useMemo(
      () => `<!doctype html><style>:root{${colors}}
html{color:var(--df-fg);font:12px/1.5 system-ui,sans-serif;background:transparent}body{margin:0;padding:4px 8px;width:max-content;min-width:calc(100% - 16px)}
table{border-collapse:collapse;border:0}th,td{padding:2px 8px;border:0;border-bottom:1px solid var(--df-border);text-align:right}tbody tr:hover{background:var(--df-hover)}a{color:var(--df-info)}</style>${withoutScripts(html)}`,
      [html, colors],
    );
    const sizes = useRef(null);
    useEffect(() => () => sizes.current?.disconnect(), []);
    const loaded = () => {
      const inner = frame.current?.contentDocument;
      if (!inner?.body) return;
      // The frame is never to go elsewhere.
      inner.addEventListener("click", (event) => {
        const link = event.target.closest?.("a[href]");
        if (!link) return;
        const href = link.getAttribute("href");
        if (href.startsWith("#")) return;
        event.preventDefault();
        if (/^https?:\/\//i.test(href)) void sdk.openUrl(href).catch(() => {});
      });
      const measure = () => setHeight(Math.min(HIGHEST, inner.documentElement.offsetHeight + (inner.documentElement.scrollWidth > inner.documentElement.clientWidth ? 16 : 0)));
      sizes.current?.disconnect();
      sizes.current = new ResizeObserver(measure);
      sizes.current.observe(inner.body);
      measure();
    };
    return h("iframe", { ref: frame, title: sdk.t("output.html"), sandbox: "allow-same-origin", srcDoc: page, onLoad: loaded, style: { display: "block", width: "100%", height, border: 0, colorScheme: "normal" } });
  }

  const NOTE = { padding: "2px 8px", fontSize: 11, color: "var(--df-fg-subtle)" };

  const Output = memo(function Output({ output }) {
    if (output.output_type === "stream") return h(Text, { text: joined(output.text), bad: output.name === "stderr" });
    if (output.output_type === "error") {
      // Kernels mark the failing part with a background its text is hard to read on.
      const trace = (output.traceback ?? []).join("\n").replace(/\x1b\[((?:\d+;)*?)43m/g, (all, before) => (/[34]8;5;$/.test(before) ? all : `\x1b[${before}1;4m`)).replaceAll("\x1b[49m", "\x1b[22;24m");
      return h(Text, { text: trace || `${output.ename}: ${output.evalue}`, bad: true });
    }
    const { kind, value, scripts } = shown(output.data ?? {});
    return h(
      "div",
      null,
      kind === "html" && h(Html, { html: value }),
      kind === "markdown" && h("div", { style: { padding: "4px 8px" } }, h(ui.Markdown, { text: value })),
      kind === "picture" && h("img", { src: value, alt: joined(output.data["text/plain"]) || sdk.t("output.picture"), style: { display: "block", maxWidth: "100%", margin: "4px 8px", background: "white" } }),
      kind === "text" && value && h(Text, { text: value }),
      scripts && h("div", { style: NOTE }, sdk.t("output.scripts")),
    );
  });

  return Output;
}
