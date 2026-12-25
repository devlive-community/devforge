// The Local History window: the snapshots the plugin keeps of the file of the active editor,
// newest first; a double click compares one with the file as it is now, and Restore puts its
// content back. A UI module: the host passes its React and components; styling uses them and
// the design variables (`var(--df-…)`).
//
// It asks the plugin's code (backend/src/lib.rs): `history {path}`, `compare {id}`,
// `restore {id}`; and looks again on `changed` for its file.

export default function define(sdk) {
  const { React, ui } = sdk;
  const h = React.createElement;
  const { useCallback, useEffect, useRef, useState } = React;

  const ROW = 24;

  function failure(error) {
    const code = (error && error.code) || "unknown";
    const key = `error.${code}`;
    const text = sdk.t(key, (error && error.params) || {});
    return text === key ? sdk.t("error.unknown", { code }) : text;
  }

  // Dates in the language of the interface, which may change while the window is open.
  let dates = null;
  const dateFormat = {
    format: (date) => {
      const language = document.documentElement.lang;
      if (!dates || dates.language !== language) dates = { language, format: new Intl.DateTimeFormat(language, { dateStyle: "medium", timeStyle: "medium" }) };
      return dates.format.format(date);
    },
  };
  const formatTime = (ms) => dateFormat.format(new Date(ms));
  const formatSize = (bytes) => (bytes < 1024 ? sdk.t("history.bytes", { count: bytes }) : sdk.t("history.kilobytes", { count: Math.round(bytes / 102.4) / 10 }));
  const nameOf = (path) => path.split(/[\\/]/).pop() || path;

  return function HistoryWindow() {
    const [path, setPath] = useState(() => sdk.activeFile());
    const [entries, setEntries] = useState(null);
    const [error, setError] = useState(null);
    const [selected, setSelected] = useState(null);
    const [confirming, setConfirming] = useState(false);
    const [busy, setBusy] = useState(false);
    const listRef = useRef(null);

    useEffect(() => sdk.onActiveFile(setPath), []);

    const load = useCallback(() => {
      if (!path) {
        setEntries(null);
        return;
      }
      sdk.backend.call("history", { path }).then(
        (answer) => {
          if (answer.path !== path) return;
          setEntries(answer.entries);
          setError(null);
        },
        (failed) => setError(failure(failed)),
      );
    }, [path]);

    useEffect(() => {
      setEntries(null);
      setSelected(null);
      load();
      return sdk.backend.on("changed", (data) => {
        if (data && data.path === path) load();
      });
    }, [load, path]);

    const items = entries || [];
    const selectedIndex = items.findIndex((entry) => entry.id === selected);
    const current = selectedIndex >= 0 ? items[selectedIndex] : null;

    useEffect(() => {
      if (selectedIndex < 0 || !listRef.current) return;
      const top = selectedIndex * ROW;
      const box = listRef.current;
      if (top < box.scrollTop) box.scrollTop = top;
      else if (top + ROW > box.scrollTop + box.clientHeight) box.scrollTop = top + ROW - box.clientHeight;
    }, [selectedIndex]);

    const compare = (entry) => {
      sdk.backend.call("compare", { id: entry.id }).then(
        (answer) => {
          setError(null);
          sdk.showDiff({
            title: sdk.t("history.diff.title", { name: nameOf(answer.path) }),
            left: { title: sdk.t("history.diff.snapshot", { time: formatTime(entry.time) }), text: answer.before },
            right: { title: sdk.t("history.diff.now"), text: answer.after },
          });
        },
        (failed) => setError(failure(failed)),
      );
    };

    const restore = () => {
      if (!current) return;
      setBusy(true);
      sdk.backend
        .call("restore", { id: current.id })
        .then(
          () => {
            setError(null);
            ui.toast({ tone: "success", title: sdk.t("history.restored", { time: formatTime(current.time) }) });
          },
          (failed) => setError(failure(failed)),
        )
        .finally(() => {
          setBusy(false);
          setConfirming(false);
          load();
        });
    };

    const onKeyDown = (event) => {
      if (items.length === 0) return;
      const move = (to) => {
        event.preventDefault();
        setSelected(items[Math.max(0, Math.min(items.length - 1, to))].id);
      };
      if (event.key === "ArrowDown") move(selectedIndex < 0 ? 0 : selectedIndex + 1);
      else if (event.key === "ArrowUp") move(selectedIndex - 1);
      else if (event.key === "Home") move(0);
      else if (event.key === "End") move(items.length - 1);
      else if (event.key === "Enter" && current) {
        event.preventDefault();
        compare(current);
      }
    };

    const toolbar = h(
      "div",
      { style: { display: "flex", alignItems: "center", gap: 4, padding: "4px 8px", borderBottom: "1px solid var(--df-border)", flexShrink: 0 } },
      h(ui.Button, { size: "sm", variant: "ghost", disabled: !current, onClick: () => current && compare(current) }, sdk.t("history.compare")),
      h(ui.Button, { size: "sm", variant: "ghost", disabled: !current || busy, onClick: () => setConfirming(true) }, sdk.t("history.restore")),
      h(ui.Button, { size: "sm", variant: "ghost", disabled: !path, onClick: load }, sdk.t("history.refresh")),
      path
        ? h("span", { title: path, style: { marginLeft: "auto", fontSize: 12, color: "var(--df-fg-muted)", whiteSpace: "nowrap", overflow: "hidden", textOverflow: "ellipsis" } }, nameOf(path))
        : null,
    );

    let body;
    if (!path) {
      body = h(ui.Empty, { title: sdk.t("history.noFile.title"), description: sdk.t("history.noFile.description") });
    } else if (error && entries === null) {
      body = h(ui.Empty, { title: sdk.t("history.failed"), description: error, action: h(ui.Button, { size: "sm", onClick: load }, sdk.t("history.retry")) });
    } else if (entries === null) {
      body = h("div", { style: { display: "flex", flex: 1, alignItems: "center", justifyContent: "center" } }, h(ui.Spinner, null));
    } else if (items.length === 0) {
      body = h("div", { style: { padding: 12, fontSize: 13, color: "var(--df-fg-subtle)" } }, sdk.t("history.empty"));
    } else {
      body = h(
        "div",
        {
          ref: listRef,
          role: "listbox",
          tabIndex: 0,
          "aria-label": sdk.t("toolwindow.history"),
          "aria-activedescendant": current ? `history-${current.id}` : undefined,
          onKeyDown,
          style: { flex: 1, minHeight: 0, overflow: "auto", outline: "none", padding: "4px 0" },
        },
        items.map((entry) =>
          h(
            "div",
            {
              key: entry.id,
              id: `history-${entry.id}`,
              role: "option",
              "aria-selected": entry.id === selected,
              onMouseDown: () => setSelected(entry.id),
              onDoubleClick: () => compare(entry),
              style: {
                display: "flex",
                alignItems: "center",
                gap: 12,
                height: ROW,
                padding: "0 12px",
                fontSize: 13,
                cursor: "default",
                whiteSpace: "nowrap",
                background: entry.id === selected ? "var(--df-active)" : "transparent",
              },
            },
            h("span", { style: { color: "var(--df-fg)", minWidth: 180 } }, formatTime(entry.time)),
            h("span", { style: { flex: 1, color: entry.label === "restore" ? "var(--df-warning)" : "var(--df-fg-muted)" } }, sdk.t(`history.label.${entry.label}`)),
            h("span", { style: { fontSize: 12, color: "var(--df-fg-subtle)" } }, formatSize(entry.size)),
          ),
        ),
      );
    }

    return h(
      "div",
      { style: { display: "flex", flexDirection: "column", flex: 1, minHeight: 0, height: "100%" } },
      toolbar,
      error && entries !== null ? h(ui.Banner, { tone: "danger", closeLabel: sdk.t("history.close"), onClose: () => setError(null) }, error) : null,
      body,
      h(ui.ConfirmDialog, {
        open: confirming,
        onOpenChange: (open) => !busy && setConfirming(open),
        title: sdk.t("history.restoreTitle"),
        message: current ? sdk.t("history.restoreMessage", { name: nameOf(path || ""), time: formatTime(current.time) }) : "",
        confirmLabel: sdk.t("history.restore"),
        cancelLabel: sdk.t("history.cancel"),
        closeLabel: sdk.t("history.close"),
        busy,
        onConfirm: restore,
      }),
    );
  };
}
