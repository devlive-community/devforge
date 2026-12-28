// The Local History window: the snapshots the plugin keeps of the file of the active editor,
// or of all files of a folder or the project, newest first; a double click compares one with the file as it is now, and Restore puts its
// content back. A UI module: the host passes its React and components; styling uses them and
// the design variables (`var(--df-…)`).
//
// It asks the plugin's code (backend/src/lib.rs): `history {path}`, `compare {id}`,
// `restore {id}`, `folder {path, deleted}`, `restoreDeleted {path, time}`, `mark {name}`; and looks
// again on `changed` for what it shows.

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
    const [active, setActive] = useState(() => sdk.activeFile());
    // What is shown: `file` (the active one), `project`, or a folder or file right-clicked.
    const [scope, setScope] = useState({ kind: "file" });
    const [deleted, setDeleted] = useState(false);
    const [marks, setMarks] = useState([]);
    const [naming, setNaming] = useState(null);
    const folder = scope.kind === "folder" || scope.kind === "project";
    const path = scope.kind === "file" ? active : (scope.path ?? null);
    const [entries, setEntries] = useState(null);
    const [error, setError] = useState(null);
    const [selected, setSelected] = useState(null);
    const [confirming, setConfirming] = useState(false);
    const [busy, setBusy] = useState(false);
    const listRef = useRef(null);

    useEffect(() => sdk.onActiveFile(setActive), []);

    useEffect(
      () =>
        sdk.onCommand("org.devlive.devforge.local-history.history.show", (args) => {
          const item = args && args.item;
          const chosen = (item && item.path) || (args && args.path);
          if (!chosen) setScope({ kind: "file" });
          else setScope({ kind: item && item.kind === "dir" ? "folder" : "one", path: chosen });
        }),
      [],
    );
    // An answer to what was asked before another scope was chosen is not shown.
    const asked = useRef(0);

    const load = useCallback(() => {
      const turn = ++asked.current;
      if (!path && !folder) {
        setEntries(null);
        return;
      }
      sdk.backend.call(folder ? "folder" : "history", folder ? { path, deleted } : { path }).then(
        (answer) => {
          if (asked.current !== turn) return;
          setEntries(answer.entries);
          setMarks(answer.marks || []);
          setError(null);
        },
        (failed) => asked.current === turn && setError(failure(failed)),
      );
    }, [path, folder, deleted]);

    useEffect(() => {
      setEntries(null);
      setSelected(null);
      load();
      // Many files may be saved or deleted at once.
      let timer = null;
      const wait = () => {
        clearTimeout(timer);
        timer = setTimeout(load, 100);
      };
      const stop = sdk.backend.on("changed", (data) => {
        if (data) wait();
      });
      return () => {
        clearTimeout(timer);
        stop();
      };
    }, [load]);

    // Named moments stand among the snapshots by their time.
    const items = [...(entries || []), ...(entries && entries.length > 0 && !deleted ? marks.map((mark) => ({ ...mark, id: `mark-${mark.id}`, mark: true })) : [])].sort((a, b) => b.time - a.time);
    const selectedIndex = items.findIndex((entry) => entry.id === selected);
    const current = selectedIndex >= 0 ? items[selectedIndex] : null;

    useEffect(() => {
      if (selectedIndex < 0 || !listRef.current) return;
      const top = selectedIndex * ROW;
      const box = listRef.current;
      if (top < box.scrollTop) box.scrollTop = top;
      else if (top + ROW > box.scrollTop + box.clientHeight) box.scrollTop = top + ROW - box.clientHeight;
    }, [selectedIndex]);

    const chosen = current && !current.mark ? current : null;
    // Those deleted with the selected one and still gone.
    const together = folder && chosen && chosen.label === "delete" ? items.filter((entry) => entry.label === "delete" && entry.time === chosen.time && entry.gone) : [];

    const compare = (entry) => {
      if (entry.mark) return;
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
      if (!chosen) return;
      setBusy(true);
      sdk.backend
        .call("restore", { id: chosen.id })
        .then(
          () => {
            setError(null);
            ui.toast({ tone: "success", title: sdk.t("history.restored", { time: formatTime(chosen.time) }) });
          },
          (failed) => setError(failure(failed)),
        )
        .finally(() => {
          setBusy(false);
          setConfirming(false);
          load();
        });
    };

    const restoreAll = () => {
      setBusy(true);
      sdk.backend
        .call("restoreDeleted", { path, time: chosen.time })
        .then(
          (answer) => {
            setError(null);
            ui.toast({ tone: "success", title: sdk.t("history.restoredCount", { count: answer.restored }) });
          },
          (failed) => setError(failure(failed)),
        )
        .finally(() => {
          setBusy(false);
          load();
        });
    };

    const addMark = () => {
      if (!naming || !naming.trim()) return;
      setBusy(true);
      sdk.backend
        .call("mark", { name: naming })
        .then(() => setNaming(null), (failed) => ui.toast({ tone: "danger", title: failure(failed) }))
        .finally(() => {
          setBusy(false);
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
      h(
        "div",
        { style: { width: 160, flexShrink: 0 } },
        h(ui.Select, {
          size: "sm",
          value: scope.kind,
          onValueChange: (kind) => setScope(kind === scope.kind ? scope : { kind }),
          options: [
            { value: "file", label: sdk.t("history.scope.file") },
            { value: "project", label: sdk.t("history.scope.project") },
            ...(scope.path ? [{ value: scope.kind, label: nameOf(scope.path) }] : []),
          ],
          "aria-label": sdk.t("history.scope"),
        }),
      ),
      folder ? h(ui.Checkbox, { checked: deleted, onCheckedChange: setDeleted, label: sdk.t("history.deletedOnly") }) : null,
      h(ui.Button, { size: "sm", variant: "ghost", disabled: !chosen, onClick: () => chosen && compare(chosen) }, sdk.t("history.compare")),
      h(ui.Button, { size: "sm", variant: "ghost", disabled: !chosen || busy, onClick: () => setConfirming(true) }, sdk.t("history.restore")),
      together.length > 1 ? h(ui.Button, { size: "sm", variant: "ghost", disabled: busy, onClick: restoreAll }, `${sdk.t("history.restoreAll")} (${together.length})`) : null,
      h(ui.Button, { size: "sm", variant: "ghost", disabled: !path && !folder, onClick: load }, sdk.t("history.refresh")),
      h(ui.Button, { size: "sm", variant: "ghost", onClick: () => setNaming("") }, sdk.t("history.mark")),
      path
        ? h("span", { title: path, style: { marginLeft: "auto", fontSize: 12, color: "var(--df-fg-muted)", whiteSpace: "nowrap", overflow: "hidden", textOverflow: "ellipsis" } }, nameOf(path))
        : null,
    );

    let body;
    if (!path && !folder) {
      body = h(ui.Empty, { title: sdk.t("history.noFile.title"), description: sdk.t("history.noFile.description") });
    } else if (error && entries === null) {
      body = h(ui.Empty, { title: sdk.t("history.failed"), description: error, action: h(ui.Button, { size: "sm", onClick: load }, sdk.t("history.retry")) });
    } else if (entries === null) {
      body = h("div", { style: { display: "flex", flex: 1, alignItems: "center", justifyContent: "center" } }, h(ui.Spinner, null));
    } else if (items.length === 0) {
      body = h("div", { style: { padding: 12, fontSize: 13, color: "var(--df-fg-subtle)" } }, sdk.t(deleted && folder ? "history.emptyDeleted" : folder ? "history.emptyFolder" : "history.empty"));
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
            entry.mark
              ? h("span", { style: { flex: 1, fontWeight: 600, color: "var(--df-primary)" } }, entry.name)
              : h(
                  React.Fragment,
                  null,
                  folder ? h("span", { title: entry.path, style: { flex: 1, minWidth: 0, overflow: "hidden", textOverflow: "ellipsis", color: entry.gone ? "var(--df-fg-muted)" : "var(--df-fg)" } }, entry.name) : null,
                  h("span", { style: { ...(folder ? { minWidth: 110 } : { flex: 1 }), color: entry.label === "restore" || entry.label === "delete" ? "var(--df-warning)" : "var(--df-fg-muted)" } }, sdk.t(`history.label.${entry.label}`)),
                  h("span", { style: { fontSize: 12, color: "var(--df-fg-subtle)" } }, formatSize(entry.size)),
                ),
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
        message: chosen ? sdk.t(chosen.gone ? "history.restoreDeletedMessage" : "history.restoreMessage", { name: nameOf(chosen.path || path || ""), time: formatTime(chosen.time) }) : "",
        confirmLabel: sdk.t("history.restore"),
        cancelLabel: sdk.t("history.cancel"),
        closeLabel: sdk.t("history.close"),
        busy,
        onConfirm: restore,
      }),
      naming === null
        ? null
        : h(
            ui.Modal,
            {
              open: true,
              onOpenChange: (open) => !busy && !open && setNaming(null),
              title: sdk.t("history.markTitle"),
              description: sdk.t("history.markHint"),
              closeLabel: sdk.t("history.close"),
              size: "sm",
              busy,
              footer: h(
                React.Fragment,
                null,
                h(ui.Button, { disabled: busy, onClick: () => setNaming(null) }, sdk.t("history.cancel")),
                h(ui.Button, { variant: "primary", disabled: !naming.trim(), loading: busy, onClick: addMark }, sdk.t("history.markAdd")),
              ),
            },
            h(
              "form",
              {
                style: { padding: 16 },
                onSubmit: (event) => {
                  event.preventDefault();
                  addMark();
                },
              },
              h(ui.Input, { value: naming, onValueChange: setNaming, autoFocus: true, "aria-label": sdk.t("history.markName") }),
            ),
          ),
    );
  };
}
