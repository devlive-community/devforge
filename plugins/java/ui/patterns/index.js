// The Java Patterns window. One side finds code by its structure and replaces the places the
// user leaves chosen; the other lists code that is in the project more than once, with a
// comparison of two places.
//
// It asks the plugin's code (java-patterns/src/lib.rs): `search`, `replace` for a change set, and
// `duplicates`, with `code` for the text of a place.

export default function define(sdk) {
  const { React, ui } = sdk;
  const h = React.createElement;
  const { useRef, useState } = React;

  const line = "1px solid var(--df-border)";
  const muted = { color: "var(--df-fg-muted)", fontSize: 12 };
  const cut = { overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" };
  const mono = { fontFamily: "var(--df-font-mono, monospace)", fontSize: 12 };
  const bar = { display: "flex", alignItems: "center", gap: 8, padding: "4px 8px", borderBottom: line, flexShrink: 0 };

  function failure(error) {
    const code = (error && error.code) || "unknown";
    const key = `error.${code}`;
    const text = sdk.t(key, (error && error.params) || {});
    return text === key ? sdk.t("error.unknown", { code }) : text;
  }

  /** Runs one question at a time; an answer to an earlier one is dropped. */
  function useAsk() {
    const [state, setState] = useState({ busy: false, error: null, answer: null });
    const asked = useRef(0);
    const ask = async (method, params) => {
      const number = ++asked.current;
      setState((now) => ({ ...now, busy: true, error: null }));
      try {
        const answer = await sdk.backend.call(method, params);
        if (number === asked.current) setState({ busy: false, error: null, answer: { ...answer, params } });
      } catch (failed) {
        if (number === asked.current) setState({ busy: false, error: failure(failed), answer: null });
      }
    };
    return { ...state, ask, clear: () => setState({ busy: false, error: null, answer: null }) };
  }

  /** What is under the bar: an error, the wait, a hint, or the results. */
  function Body({ state, hint, children }) {
    const middle = { display: "flex", alignItems: "center", justifyContent: "center", height: "100%" };
    let inside = children;
    if (state.busy) inside = h("div", { style: middle }, h(ui.Spinner, null));
    else if (state.error) inside = h("div", { role: "alert", style: { padding: 8, fontSize: 12, color: "var(--df-danger)" } }, state.error);
    else if (!state.answer) inside = hint;
    return h("div", { style: { flex: 1, minHeight: 0, overflow: "auto" } }, inside);
  }

  const idOf = (path, place) => `${place.start}:${place.end}:${path}`;

  function SearchTab() {
    const [pattern, setPattern] = useState("");
    const [template, setTemplate] = useState("");
    // Places the user took out.
    const [out, setOut] = useState(() => new Set());
    const [replacing, setReplacing] = useState(false);
    const state = useAsk();
    const { answer } = state;
    const search = () => {
      if (!pattern.trim() || state.busy) return;
      setOut(new Set());
      void state.ask("search", { pattern, ...(template.trim() ? { template } : {}) });
    };
    const field = (label, value, change, placeholder) =>
      h(
        "div",
        { style: { flex: 1, minWidth: 0, display: "flex", flexDirection: "column", gap: 4 } },
        h("div", { style: muted }, label),
        h(ui.CodeField, { value, onValueChange: change, "aria-label": label, placeholder, onSubmit: search, style: { height: 72 } }),
      );
    const chosen = answer ? answer.files.flatMap((file) => file.places.filter((place) => !out.has(idOf(file.path, place))).map((place) => ({ path: file.path, start: place.start, end: place.end }))) : [];
    const replaces = answer && answer.params.template !== undefined;
    const replace = async () => {
      if (replacing || chosen.length === 0) return;
      setReplacing(true);
      try {
        const made = await sdk.backend.call("replace", { pattern: answer.params.pattern, template: answer.params.template, places: chosen });
        if (made.done > 0) await sdk.applyChanges(made.changeSet);
        ui.toast({ title: sdk.t(made.left > 0 ? "patterns.replaced.some" : "patterns.replaced", { count: made.done, left: made.left }), tone: made.left > 0 ? "warning" : "success" });
        if (made.done > 0) state.clear();
      } catch (failed) {
        ui.toast({ title: failure(failed), tone: "danger" });
      } finally {
        setReplacing(false);
      }
    };
    const toggle = (ids, kept) =>
      setOut((now) => {
        const next = new Set(now);
        for (const id of ids) kept ? next.delete(id) : next.add(id);
        return next;
      });

    const rowOf = (file, place) => {
      const id = idOf(file.path, place);
      return h(
        "div",
        { key: id, role: "listitem", style: { display: "flex", alignItems: "center", gap: 8, padding: "2px 8px 2px 24px" } },
        replaces ? h(ui.Checkbox, { checked: !out.has(id), onCheckedChange: (kept) => toggle([id], kept), "aria-label": sdk.t("patterns.choose", { line: place.at.line + 1 }) }) : null,
        h(
          "button",
          { type: "button", onClick: () => sdk.openFile(file.path, place.at), title: place.text, style: { ...mono, flex: 1, minWidth: 0, display: "flex", gap: 8, border: "none", background: "none", color: "var(--df-fg)", padding: 0, textAlign: "left", cursor: "pointer" } },
          h("span", { style: { color: "var(--df-fg-subtle)", width: 40, flexShrink: 0, textAlign: "right" } }, place.at.line + 1),
          h("span", { style: { ...cut, flex: 1 } }, place.text),
          replaces ? h("span", { title: place.after, style: { ...cut, flex: 1, color: "var(--df-success)" } }, place.after.replace(/\s*\n\s*/g, " ")) : null,
        ),
      );
    };
    const results = answer
      ? h(
          "div",
          { role: "list", "aria-label": sdk.t("patterns.results") },
          h("div", { role: "status", style: { ...muted, padding: "4px 8px" } }, sdk.t(answer.limited ? "patterns.count.limited" : "patterns.count", { count: answer.count, files: answer.read })),
          answer.files.map((file) => {
            const ids = file.places.map((place) => idOf(file.path, place));
            return h(
              React.Fragment,
              { key: file.path },
              h(
                "div",
                { style: { display: "flex", alignItems: "center", gap: 8, padding: "4px 8px", fontSize: 12, fontWeight: 500 } },
                replaces ? h(ui.Checkbox, { checked: ids.some((id) => !out.has(id)), onCheckedChange: (kept) => toggle(ids, kept), "aria-label": file.relative }) : null,
                h("span", { style: cut, title: file.path }, file.relative),
              ),
              file.places.map((place) => rowOf(file, place)),
            );
          }),
        )
      : null;
    return h(
      React.Fragment,
      null,
      h(
        "div",
        { style: { ...bar, alignItems: "flex-end" } },
        field(sdk.t("patterns.pattern"), pattern, setPattern, "$a$.equals($b$)"),
        field(sdk.t("patterns.template"), template, setTemplate, "Objects.equals($a$, $b$)"),
        h(
          "div",
          { style: { display: "flex", flexDirection: "column", gap: 4, width: 120, flexShrink: 0 } },
          h(ui.Button, { size: "sm", variant: "primary", onClick: search, disabled: !pattern.trim() || state.busy }, sdk.t("patterns.search")),
          h(ui.Button, { size: "sm", variant: "secondary", onClick: () => void replace(), disabled: !replaces || state.busy || replacing || chosen.length === 0 }, sdk.t("patterns.replace", { count: replaces ? chosen.length : 0 })),
        ),
      ),
      h(Body, { state, hint: h("div", { style: { ...muted, padding: 8, whiteSpace: "pre-line", lineHeight: "20px" } }, sdk.t("patterns.hint")) }, results),
    );
  }

  const SIZES = [30, 50, 100, 200];

  function DuplicatesTab() {
    const [least, setLeast] = useState("50");
    const [alike, setAlike] = useState(false);
    const [open, setOpen] = useState(() => new Set());
    const state = useAsk();
    const { answer } = state;
    const find = () => {
      setOpen(new Set());
      void state.ask("duplicates", { least: Number(least), alike });
    };
    const compare = async (left, right) => {
      const side = async (place) => ({
        title: `${place.relative}:${place.at.line + 1}`,
        text: (await sdk.backend.call("code", { path: place.path, start: place.start, end: place.end })).code,
      });
      try {
        sdk.showDiff({ title: sdk.t("duplicates.compare"), left: await side(left), right: await side(right) });
      } catch (failed) {
        ui.toast({ title: failure(failed), tone: "danger" });
      }
    };
    const groupOf = (group, number) => {
      const shown = open.has(number);
      const [first] = group.places;
      const toggle = () =>
        setOpen((now) => {
          const next = new Set(now);
          if (!next.delete(number)) next.add(number);
          return next;
        });
      return h(
        "div",
        { key: number, role: "listitem", style: { borderBottom: line } },
        h(
          "button",
          { type: "button", "aria-expanded": shown, onClick: toggle, style: { display: "flex", alignItems: "center", gap: 8, width: "100%", padding: "4px 8px", border: "none", background: "none", color: "var(--df-fg)", textAlign: "left", cursor: "pointer", fontSize: 12 } },
          h("span", { "aria-hidden": true, style: { width: 12, flexShrink: 0, color: "var(--df-fg-subtle)" } }, shown ? "▾" : "▸"),
          h("span", { style: { width: 200, flexShrink: 0 } }, sdk.t("duplicates.group", { places: group.places.length, lines: first.lines })),
          h("span", { style: { ...mono, ...cut, flex: 1 } }, first.text),
        ),
        shown
          ? group.places.map((place, at) =>
              h(
                "div",
                { key: at, style: { display: "flex", alignItems: "center", gap: 8, padding: "2px 8px 2px 28px", fontSize: 12 } },
                h("button", { type: "button", title: place.path, onClick: () => sdk.openFile(place.path, place.at), style: { ...cut, flex: 1, minWidth: 0, border: "none", background: "none", color: "var(--df-fg)", padding: 0, textAlign: "left", cursor: "pointer" } }, `${place.relative}:${place.at.line + 1}`),
                at > 0 ? h(ui.Button, { size: "sm", variant: "ghost", onClick: () => void compare(first, place) }, sdk.t("duplicates.compare")) : null,
              ),
            )
          : null,
      );
    };
    const results = answer
      ? answer.groups.length === 0
        ? h(ui.Empty, { title: sdk.t("duplicates.none"), description: sdk.t("duplicates.none.description", { files: answer.read }) })
        : h(
            "div",
            { role: "list", "aria-label": sdk.t("duplicates.tab") },
            h("div", { role: "status", style: { ...muted, padding: "4px 8px", borderBottom: line } }, sdk.t(answer.count > answer.groups.length || answer.limited ? "duplicates.count.limited" : "duplicates.count", { count: answer.count, shown: answer.groups.length, files: answer.read })),
            answer.groups.map(groupOf),
          )
      : null;
    return h(
      React.Fragment,
      null,
      h(
        "div",
        { style: bar },
        h("span", { style: { fontSize: 12 } }, sdk.t("duplicates.least")),
        h("div", { style: { width: 140 } }, h(ui.Select, { size: "sm", value: least, onValueChange: setLeast, "aria-label": sdk.t("duplicates.least"), options: SIZES.map((size) => ({ value: String(size), label: sdk.t("duplicates.words", { count: size }) })) })),
        h(ui.Checkbox, { checked: alike, onCheckedChange: setAlike, label: sdk.t("duplicates.alike") }),
        h("div", { style: { flex: 1 } }),
        h(ui.Button, { size: "sm", variant: "primary", onClick: find, disabled: state.busy }, sdk.t("duplicates.find")),
      ),
      h(Body, { state, hint: h("div", { style: { ...muted, padding: 8 } }, sdk.t("duplicates.hint")) }, results),
    );
  }

  return function PatternsWindow() {
    const [tab, setTab] = useState("search");
    const tabOf = (id) =>
      h(
        "button",
        { key: id, type: "button", role: "tab", "aria-selected": tab === id, onClick: () => setTab(id), style: { border: "none", borderBottom: `2px solid ${tab === id ? "var(--df-primary)" : "transparent"}`, background: "none", padding: "6px 8px", fontSize: 12, color: tab === id ? "var(--df-fg)" : "var(--df-fg-muted)", cursor: "pointer" } },
        sdk.t(`${id === "search" ? "patterns" : "duplicates"}.tab`),
      );
    // Both stay, with what was found.
    const side = (id, content) => h("div", { key: id, role: "tabpanel", style: { display: tab === id ? "flex" : "none", flexDirection: "column", flex: 1, minHeight: 0 } }, content);
    return h(
      "div",
      { style: { display: "flex", flexDirection: "column", height: "100%" } },
      h("div", { role: "tablist", style: { display: "flex", gap: 4, padding: "0 8px", borderBottom: line, flexShrink: 0 } }, tabOf("search"), tabOf("duplicates")),
      side("search", h(SearchTab)),
      side("duplicates", h(DuplicatesTab)),
    );
  };
}
