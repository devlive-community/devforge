// The viewer of fonts: a text of the user's in several sizes, and every character. A UI module:
// the host passes its React and components, and the file, whose bytes are read in parts.

import { characterAt, countOf, indexOf, numberOf, wanted } from "./characters.js";
import { readFont } from "./sfnt.js";

const PART = 1024 * 1024;
/** The largest file read; fonts of all of Chinese are some 20 MB. */
const MOST = 128 * 1024 * 1024;
const SIZES = [12, 16, 20, 28, 40, 60];
const CELL = 52;
/** What is shown of a font that does not tell its characters. */
const USUAL = [[0x21, 0x7e], [0xa1, 0xff]];
let made = 0;

export default function define(sdk) {
  const { React, ui } = sdk;
  const h = React.createElement;
  const { useEffect, useLayoutEffect, useMemo, useRef, useState } = React;
  const LINE = "1px solid var(--df-border)";
  const MUTED = { color: "var(--df-fg-muted)" };

  async function load(file, live) {
    if (file.size > MOST) throw new Error(sdk.t("fonts.large"));
    const bytes = new Uint8Array(file.size);
    for (let at = 0; at < file.size && live(); at += PART) bytes.set(await file.bytes(at, Math.min(PART, file.size - at)), at);
    if (!live()) return null;
    let about = null;
    let face;
    try {
      about = await readFont(bytes);
      face = await new FontFace(`df-font-${(made += 1)}`, bytes.buffer).load();
    } catch {
      about = null;
    }
    if (!about) throw new Error(sdk.t("fonts.broken"));
    return { about, face };
  }

  function Characters({ ranges, style, listed }) {
    const box = useRef(null);
    const [view, setView] = useState({ top: 0, width: 600, height: 300 });
    const [chosen, setChosen] = useState(null);
    const [typed, setTyped] = useState("");
    const count = useMemo(() => countOf(ranges), [ranges]);
    const columns = Math.max(1, Math.floor(view.width / CELL));
    const rows = Math.ceil(count / columns);
    useLayoutEffect(() => {
      const element = box.current;
      const measure = () => element.clientHeight && setView((old) => ({ ...old, width: element.clientWidth, height: element.clientHeight }));
      measure();
      const watch = new ResizeObserver(measure);
      watch.observe(element);
      return () => watch.disconnect();
    }, []);
    const show = (index) => {
      setChosen(characterAt(ranges, index));
      const top = Math.floor(index / columns) * CELL;
      const element = box.current;
      if (top < element.scrollTop || top + CELL > element.scrollTop + element.clientHeight) element.scrollTop = Math.max(0, top - element.clientHeight / 2);
    };
    const code = wanted(typed);
    const place = code === undefined ? -1 : indexOf(ranges, code);
    const missing = typed.trim() !== "" && place < 0;
    const look = (text) => {
      setTyped(text);
      const next = wanted(text);
      const at = next === undefined ? -1 : indexOf(ranges, next);
      if (at >= 0) show(at);
    };
    const copy = async () => {
      try {
        await navigator.clipboard.writeText(String.fromCodePoint(chosen));
        ui.toast({ title: sdk.t("fonts.copied"), tone: "success" });
      } catch {
        ui.toast({ title: sdk.t("fonts.notCopied"), tone: "danger" });
      }
    };
    const cells = [];
    const first = Math.max(0, Math.floor(view.top / CELL) - 1) * columns;
    const last = Math.min(count, (Math.ceil((view.top + view.height) / CELL) + 1) * columns);
    for (let index = first; index < last; index += 1) {
      const one = characterAt(ranges, index);
      cells.push(h("button", {
        key: one, type: "button", title: numberOf(one), "aria-label": `${String.fromCodePoint(one)} ${numberOf(one)}`, "aria-pressed": one === chosen,
        onClick: () => setChosen(one),
        style: {
          ...style, position: "absolute", top: Math.floor(index / columns) * CELL, left: (index % columns) * CELL, width: CELL - 4, height: CELL - 4, fontSize: 24, lineHeight: 1,
          overflow: "hidden", borderRadius: "var(--df-radius-sm, 4px)", cursor: "pointer", color: "var(--df-fg)",
          border: one === chosen ? "1px solid var(--df-primary)" : LINE, background: one === chosen ? "var(--df-primary-soft)" : "transparent",
        },
      }, String.fromCodePoint(one)));
    }
    return h(React.Fragment, null,
      h("div", { style: { display: "flex", alignItems: "center", flexWrap: "wrap", gap: 8, padding: "6px 12px", borderTop: LINE, borderBottom: LINE } },
        h("span", null, listed ? sdk.t("fonts.characters", { count }) : sdk.t("fonts.usual")),
        h("div", { style: { width: 200 } }, h(ui.Input, { size: "sm", value: typed, invalid: missing, placeholder: sdk.t("fonts.find"), "aria-label": sdk.t("fonts.find"), onValueChange: look })),
        h("span", { role: "status", style: MUTED }, missing ? sdk.t(listed ? "fonts.absent" : "fonts.unknown") : ""),
        h("span", { style: { flex: 1 } }),
        chosen === null || chosen === undefined ? null : h("span", { style: { fontFamily: "var(--font-mono)" } }, numberOf(chosen)),
        chosen === null || chosen === undefined ? null : h(ui.Button, { size: "sm", variant: "secondary", onClick: () => void copy() }, sdk.t("fonts.copy"))),
      h("div", { ref: box, role: "group", "aria-label": sdk.t("fonts.list"), onScroll: (event) => { const top = event.currentTarget.scrollTop; setView((old) => ({ ...old, top })); }, style: { flex: 1, minHeight: 120, overflow: "auto", margin: "8px 12px" } },
        h("div", { style: { position: "relative", height: rows * CELL } }, cells)));
  }

  function Font({ about, face, kept, size }) {
    const { names, axes } = about;
    const [text, setText] = useState(kept.text ?? sdk.t("fonts.sample"));
    const [settings, setSettings] = useState(kept.settings ?? {});
    Object.assign(kept, { text, settings });
    const varied = axes.map(({ tag, value }) => `"${tag}" ${settings[tag] ?? value}`).join(", ");
    const style = { fontFamily: `"${face.family}"`, fontVariationSettings: varied || "normal" };
    // Those are shown in a font of the system, which must not be taken for this one.
    const lacking = about.ranges ? [...new Set(text)].filter((one) => one.trim() && indexOf(about.ranges, one.codePointAt(0)) < 0) : [];
    const facts = [
      names.get(17) ?? names.get(2), about.format, names.get(5),
      about.glyphs === undefined ? null : sdk.t("fonts.glyphs", { count: about.glyphs }),
      about.units ? sdk.t("fonts.units", { count: about.units }) : null,
      sdk.t("fonts.size", { size: Math.max(1, Math.round(size / 1024)) }),
    ].filter(Boolean);
    const more = [names.get(9), names.get(0), names.get(13)].filter(Boolean);
    return h("div", { style: { display: "flex", flexDirection: "column", flex: 1, minHeight: 0, fontSize: 12, color: "var(--df-fg)" } },
      h("div", { style: { padding: "10px 12px 6px" } },
        h("div", { style: { fontSize: 16, fontWeight: 600 } }, names.get(16) ?? names.get(1) ?? names.get(4) ?? kept.name),
        h("div", { style: { ...MUTED, marginTop: 2 } }, facts.join(" · ")),
        more.length ? h("div", { title: more.join("\n"), style: { ...MUTED, marginTop: 2, overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" } }, more.join(" · ")) : null),
      h("div", { style: { padding: "0 12px 8px" } }, h(ui.Input, { value: text, "aria-label": sdk.t("fonts.text"), placeholder: sdk.t("fonts.text"), onValueChange: setText }),
        lacking.length ? h("div", { role: "note", style: { ...MUTED, marginTop: 4 } }, sdk.t("fonts.lacking", { characters: lacking.slice(0, 20).join(" ") + (lacking.length > 20 ? " …" : "") })) : null),
      axes.length ? h("div", { style: { display: "flex", flexWrap: "wrap", gap: "4px 16px", padding: "0 12px 8px" } }, axes.map(({ tag, name, min, max, value }) => {
        const now = settings[tag] ?? value;
        return h("label", { key: tag, style: { display: "flex", alignItems: "center", gap: 6 } }, name,
          h("div", { style: { width: 72 } }, h(ui.Input, {
            size: "sm", type: "number", min, max, step: max - min > 10 ? 1 : "any", value: String(now), "aria-label": name,
            onValueChange: (typed) => { const next = Number(typed); if (typed !== "" && Number.isFinite(next)) setSettings({ ...settings, [tag]: Math.max(min, Math.min(max, next)) }); },
          })),
          h("span", { style: MUTED }, `${min}–${max}`));
      })) : null,
      h("div", { role: "img", "aria-label": text, style: { flexShrink: 1, minHeight: 60, maxHeight: "45%", overflow: "auto", padding: "0 12px 8px" } }, SIZES.map((one) =>
        h("div", { key: one, style: { display: "flex", alignItems: "baseline", gap: 10 } },
          h("span", { style: { ...MUTED, width: 20, flexShrink: 0, textAlign: "right" } }, one),
          h("span", { style: { ...style, fontSize: one, lineHeight: 1.35, whiteSpace: "pre" } }, text)))),
      h(Characters, { ranges: about.ranges ?? USUAL, listed: about.ranges !== null, style }));
  }

  return function Viewer({ file }) {
    const [font, setFont] = useState(null);
    const [problem, setProblem] = useState(null);
    const [attempt, setAttempt] = useState(0);
    const kept = useRef({}).current;
    kept.name = file.name;
    useEffect(() => {
      let live = true;
      setProblem(null);
      load(file, () => live).then((loaded) => {
        if (!live || !loaded) return;
        document.fonts.add(loaded.face);
        setFont({ ...loaded, size: file.size });
      }, (reason) => {
        if (!live) return;
        setFont(null);
        setProblem(reason?.message ?? String(reason));
      });
      return () => {
        live = false;
      };
    }, [file, attempt]);
    useEffect(() => () => void (font && document.fonts.delete(font.face)), [font]);
    if (font) return h(Font, { ...font, kept, key: font.face.family });
    return h("div", { style: { display: "flex", flex: 1, alignItems: "center", justifyContent: "center", padding: 24, fontSize: 12 } },
      problem
        ? h(ui.Empty, { title: problem, action: h(ui.Button, { onClick: () => setAttempt((n) => n + 1) }, sdk.t("fonts.again")) })
        : h("div", { style: { display: "flex", gap: 8, alignItems: "center" } }, h(ui.Spinner, { label: sdk.t("fonts.opening") }), sdk.t("fonts.opening")));
  };
}
