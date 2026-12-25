// The Translations window: the keys of a set of `.properties` files that differ in their
// language, with the text of each language beside each other. A click on a text changes it, one
// on a key opens it in its file; keys and languages are added and taken out.
//
// It asks the plugin's code (backend/src/bundles.rs): `translations`, and `change` for the
// change set of what the user did.

export default function define(sdk) {
  const { React, ui } = sdk;
  const h = React.createElement;
  const { useCallback, useEffect, useMemo, useRef, useState } = React;

  /** The most keys drawn; typing more narrows them. */
  const MOST = 400;
  const KEY_WIDTH = 240;
  const TEXT_WIDTH = 240;
  const line = "1px solid var(--df-border)";
  const muted = { color: "var(--df-fg-muted)", fontSize: 12 };
  const cut = { overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" };
  const cell = { ...cut, flex: `1 0 ${TEXT_WIDTH}px`, width: TEXT_WIDTH, padding: "4px 8px", borderRight: line, fontSize: 12, cursor: "text" };

  function failure(error) {
    const code = (error && error.code) || "unknown";
    const key = `error.${code}`;
    const text = sdk.t(key, (error && error.params) || {});
    return text === key ? sdk.t("error.unknown", { code }) : text;
  }

  const languageOf = (file) => file.language || sdk.t("translations.default");

  /** A text being changed: Enter or leaving it keeps it, Escape does not, Shift+Enter is a new line. */
  function Field({ text, label, onDone }) {
    const [value, setValue] = useState(text);
    const done = useRef(false);
    const end = (kept) => {
      if (done.current) return;
      done.current = true;
      onDone(kept === text ? undefined : kept);
    };
    return h("textarea", {
      autoFocus: true,
      "aria-label": label,
      value,
      rows: Math.min(6, value.split("\n").length),
      onChange: (event) => setValue(event.target.value),
      onFocus: (event) => event.target.select(),
      onBlur: () => end(value),
      onKeyDown: (event) => {
        if (event.nativeEvent.isComposing) return;
        if (event.key === "Enter" && !event.shiftKey) {
          event.preventDefault();
          end(value);
        } else if (event.key === "Escape") {
          event.stopPropagation();
          end(text);
        }
      },
      style: { width: "100%", resize: "none", border: "none", outline: "none", padding: 0, background: "transparent", color: "var(--df-fg)", font: "inherit", lineHeight: "18px", display: "block" },
    });
  }

  /** The dialog for a key or a language more. */
  function AddDialog({ kind, first, onClose, onAdd }) {
    const [name, setName] = useState("");
    const [text, setText] = useState("");
    const [error, setError] = useState(null);
    const [busy, setBusy] = useState(false);
    const add = async () => {
      if (busy || !name.trim()) return;
      setBusy(true);
      try {
        await onAdd(kind === "key" ? { do: "add", key: name, text } : { do: "language", language: name });
        onClose();
      } catch (failed) {
        setError(failure(failed));
        setBusy(false);
      }
    };
    const enter = (event) => event.key === "Enter" && !event.nativeEvent.isComposing && void add();
    const field = (label, value, change, more) =>
      h("label", { style: { display: "flex", flexDirection: "column", gap: 4, fontSize: 12 } }, label, h(ui.Input, { value, onValueChange: change, onKeyDown: enter, "aria-label": label, ...more }));
    return h(
      ui.Modal,
      {
        open: true, size: "sm", busy, closeLabel: sdk.t("translations.close"),
        onOpenChange: (open) => !open && onClose(),
        title: sdk.t(`translations.add.${kind}`),
        footer: h(
          React.Fragment,
          null,
          h(ui.Button, { variant: "ghost", onClick: onClose, disabled: busy }, sdk.t("translations.cancel")),
          h(ui.Button, { variant: "primary", onClick: () => void add(), disabled: busy || !name.trim() }, sdk.t("translations.add")),
        ),
      },
      h(
        "div",
        { style: { display: "flex", flexDirection: "column", gap: 12 } },
        kind === "key"
          ? [
              h(React.Fragment, { key: "key" }, field(sdk.t("translations.key"), name, setName, { autoFocus: true })),
              h(React.Fragment, { key: "text" }, field(sdk.t("translations.text", { language: languageOf(first) }), text, setText)),
            ]
          : field(sdk.t("translations.language"), name, setName, { autoFocus: true, placeholder: "zh_CN" }),
        // Room for it from the start, so that the dialog keeps its height.
        h("div", { role: "alert", style: { minHeight: 32, fontSize: 12, color: "var(--df-danger)" } }, error),
      ),
    );
  }

  return function TranslationsWindow() {
    const [bundles, setBundles] = useState(null);
    const [error, setError] = useState(null);
    const [chosen, setChosen] = useState(null);
    const [query, setQuery] = useState("");
    const [lacking, setLacking] = useState(false);
    const [editing, setEditing] = useState(null);
    const [adding, setAdding] = useState(null);
    // The last question asked; answers to earlier ones are of no use.
    const asked = useRef(0);

    const read = useCallback(async () => {
      const number = ++asked.current;
      try {
        const answer = await sdk.backend.call("translations");
        if (number !== asked.current) return;
        setBundles(answer.bundles);
        setError(null);
      } catch (failed) {
        if (number === asked.current) setError(failure(failed));
      }
    }, []);
    // The window shows the files the user works in, as they are now.
    const [active, setActive] = useState(() => sdk.activeFile());
    useEffect(() => void read(), [read, active]);
    useEffect(() => sdk.onActiveFile(setActive), []);
    // One of the files was saved.
    useEffect(() => sdk.backend.on("changed", () => void read()), [read]);
    const of = (path) => (bundles || []).find((bundle) => bundle.files.some((file) => file.path === path));
    const inEditor = of(active);
    useEffect(() => {
      if (inEditor) setChosen(inEditor.id);
    }, [inEditor && inEditor.id, active]);
    useEffect(() => setEditing(null), [chosen]);

    const bundle = (bundles || []).find((one) => one.id === chosen) || (bundles || [])[0];
    const lacks = (row) => row.cells.some((text) => text === null);
    const missing = useMemo(() => (bundle ? bundle.rows.reduce((sum, row) => sum + row.cells.filter((text) => text === null).length, 0) : 0), [bundle]);
    const shown = useMemo(() => {
      const words = query.toLowerCase().split(/\s+/).filter(Boolean);
      return (bundle ? bundle.rows : []).filter((row) => {
        if (lacking && !lacks(row)) return false;
        const text = `${row.key} ${row.cells.map((one) => (one ? one.text : "")).join(" ")}`.toLowerCase();
        return words.every((word) => text.includes(word));
      });
    }, [bundle, query, lacking]);

    const make = async (change) => {
      await sdk.applyChanges(await sdk.backend.call("change", { ...change, bundle: bundle.id }));
      await read();
    };
    const attempt = (change) => make(change).catch((failed) => ui.toast({ title: failure(failed), tone: "danger" }));

    if (error) return h(ui.Empty, { title: error });
    if (bundles === null) return h("div", { style: { display: "flex", alignItems: "center", justifyContent: "center", height: "100%" } }, h(ui.Spinner, null));
    if (!bundle) return h(ui.Empty, { title: sdk.t("translations.none.title"), description: sdk.t("translations.none.description") });

    const head = h(
      "div",
      { style: { display: "flex", alignItems: "center", gap: 8, padding: "4px 8px", borderBottom: line, flexShrink: 0 } },
      bundles.length > 1
        ? h("div", { style: { width: 260, flexShrink: 0 } }, h(ui.Select, {
            size: "sm", value: bundle.id, onValueChange: setChosen, "aria-label": sdk.t("translations.bundle"),
            options: bundles.map((one) => ({ value: one.id, label: one.folder ? `${one.name} (${one.folder})` : one.name })),
          }))
        : null,
      h("div", { style: { width: 220, flexShrink: 0 } }, h(ui.Input, { size: "sm", type: "search", value: query, onValueChange: setQuery, placeholder: sdk.t("translations.filter"), "aria-label": sdk.t("translations.filter") })),
      h(ui.Checkbox, { checked: lacking, onCheckedChange: setLacking, label: sdk.t("translations.lacking") }),
      h("span", { style: { ...muted, ...cut, flex: 1 } }, sdk.t("translations.count", { keys: bundle.rows.length, missing })),
      h(ui.Button, { size: "sm", variant: "ghost", onClick: () => setAdding("key") }, sdk.t("translations.add.key")),
      h(ui.Button, { size: "sm", variant: "ghost", onClick: () => setAdding("language") }, sdk.t("translations.add.language")),
      h(ui.Button, { size: "sm", variant: "ghost", onClick: () => void read() }, sdk.t("translations.refresh")),
    );

    const width = KEY_WIDTH + bundle.files.length * TEXT_WIDTH;
    const keyCell = { ...cut, width: KEY_WIDTH, flexShrink: 0, padding: "4px 8px", borderRight: line, position: "sticky", left: 0, background: "var(--df-surface)", fontSize: 12 };
    const titles = h(
      "div",
      { role: "row", style: { display: "flex", position: "sticky", top: 0, zIndex: 2, background: "var(--df-surface-2)", borderBottom: line } },
      h("div", { role: "columnheader", style: { ...keyCell, background: "var(--df-surface-2)", fontWeight: 500 } }, sdk.t("translations.key")),
      bundle.files.map((file) => h("div", { key: file.path, role: "columnheader", title: file.path, style: { ...cell, cursor: "default", fontWeight: 500 } }, languageOf(file))),
    );
    const rowOf = (row) => {
      const where = row.cells.findIndex((text) => text !== null);
      return h(
        "div",
        { key: row.key, role: "row", style: { display: "flex", borderBottom: line } },
        h(
          "div",
          { role: "rowheader", style: { ...keyCell, display: "flex", alignItems: "center", gap: 4, zIndex: 1 } },
          h("span", { title: row.key, onClick: () => sdk.openFile(bundle.files[where].path, row.cells[where].at), style: { ...cut, flex: 1, cursor: "pointer", fontFamily: "var(--df-font-mono, monospace)" } }, row.key),
          h("button", {
            type: "button", title: sdk.t("translations.remove"), "aria-label": sdk.t("translations.remove.key", { key: row.key }), onClick: () => void attempt({ do: "remove", key: row.key }),
            style: { border: "none", background: "none", color: "var(--df-fg-subtle)", cursor: "pointer", padding: "0 2px", fontSize: 14, lineHeight: "18px" },
          }, "×"),
        ),
        bundle.files.map((file, column) => {
          const text = row.cells[column];
          const label = `${row.key} ${languageOf(file)}`;
          const at = `${row.key}\n${file.path}`;
          if (editing === at) {
            return h(
              "div",
              { key: file.path, role: "cell", style: { ...cell, whiteSpace: "normal", boxShadow: "inset 0 0 0 2px var(--df-ring)" } },
              h(Field, {
                label, text: text ? text.text : "",
                onDone: (value) => {
                  setEditing(null);
                  if (value !== undefined) void attempt({ do: "set", path: file.path, key: row.key, text: value === "" ? null : value });
                },
              }),
            );
          }
          const start = () => setEditing(at);
          return h(
            "div",
            {
              key: file.path, role: "cell", tabIndex: 0, "aria-label": label, title: text ? text.text : undefined, onClick: start,
              onKeyDown: (event) => event.key === "Enter" && (event.preventDefault(), start()),
              style: { ...cell, ...(text ? {} : { background: "var(--df-danger-soft)", color: "var(--df-danger)" }) },
            },
            text ? text.text.replace(/\n/g, " ↵ ") || h("span", { style: muted }, sdk.t("translations.empty")) : sdk.t("translations.missing"),
          );
        }),
      );
    };

    return h(
      "div",
      { style: { display: "flex", flexDirection: "column", height: "100%" } },
      head,
      h(
        "div",
        { style: { flex: 1, minHeight: 0, overflow: "auto" } },
        h(
          "div",
          { role: "table", "aria-label": bundle.name, style: { minWidth: width } },
          titles,
          shown.slice(0, MOST).map(rowOf),
        ),
        shown.length === 0 ? h("div", { style: { ...muted, padding: 8 } }, sdk.t(bundle.rows.length === 0 ? "translations.noKeys" : "translations.noMatch")) : null,
        shown.length > MOST ? h("div", { style: { ...muted, padding: 8 } }, sdk.t("translations.more", { count: MOST })) : null,
      ),
      adding ? h(AddDialog, { kind: adding, first: bundle.files[0], onClose: () => setAdding(null), onAdd: make }) : null,
    );
  };
}
