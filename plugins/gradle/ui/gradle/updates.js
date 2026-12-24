// The dependency updates of a project: the versions its build files write down for which Maven
// Central has a newer one, each brought up to date with a click. Central is asked when the user
// says so, since it learns which artifacts the project uses.
//
// The plugin's code answers `updates` with `{items: [{names, version, latest, path, file, start,
// end}]}`: `file` as shown, `start` and `end` the bytes of the version in the file at `path`.

export function defineUpdates(sdk, failure) {
  const { React, ui } = sdk;
  const h = React.createElement;
  const { useCallback, useState } = React;
  const muted = { fontSize: 12, color: "var(--df-fg-subtle)", overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" };
  const centered = { display: "flex", flex: 1, alignItems: "center", justifyContent: "center" };

  function changesOf(items) {
    const files = new Map();
    for (const item of items) {
      const edits = files.get(item.path) || [];
      edits.push({ start: item.start, end: item.end, old: item.version, text: item.latest });
      files.set(item.path, edits);
    }
    return [...files].map(([path, edits]) => ({ path, kind: "edit", edits }));
  }

  return function Updates() {
    const [items, setItems] = useState(null);
    const [busy, setBusy] = useState(false);
    const [error, setError] = useState(null);

    const check = useCallback(async () => {
      setBusy(true);
      try {
        setItems((await sdk.backend.call("updates")).items);
        setError(null);
      } catch (failed) {
        setError(failure(failed));
      } finally {
        setBusy(false);
      }
    }, []);

    const update = async (chosen) => {
      setBusy(true);
      await sdk.applyChanges({ title: "updates.title", changes: changesOf(chosen) });
      // The places after each change have moved.
      await check();
    };

    if (!items) {
      if (busy) return h("div", { style: centered }, h(ui.Spinner, null));
      return h(ui.Empty, {
        title: sdk.t("updates.title"),
        description: error || sdk.t("updates.hint"),
        action: h(ui.Button, { size: "sm", onClick: check }, sdk.t("updates.check")),
      });
    }
    return h(
      "div",
      { style: { display: "flex", flexDirection: "column", flex: 1, minHeight: 0 } },
      h(
        "div",
        { style: { display: "flex", alignItems: "center", gap: 8, padding: "4px 8px", flexShrink: 0 } },
        h("span", { style: { flex: 1, fontSize: 12, color: "var(--df-fg-subtle)" } }, sdk.t("updates.count", { count: items.length })),
        busy ? h(ui.Spinner, null) : null,
        h(ui.Button, { size: "sm", variant: "ghost", disabled: busy, onClick: check }, sdk.t("updates.again")),
        h(ui.Button, { size: "sm", disabled: busy || items.length === 0, onClick: () => update(items) }, sdk.t("updates.all")),
      ),
      error ? h(ui.Banner, { tone: "danger" }, error) : null,
      h(
        "div",
        { role: "list", "aria-label": sdk.t("updates.title"), style: { flex: 1, minHeight: 0, overflow: "auto" } },
        items.map((item) =>
          h(
            "div",
            { key: `${item.path}:${item.start}`, role: "listitem", style: { display: "flex", alignItems: "center", gap: 8, padding: "4px 8px" } },
            h(
              "div",
              { style: { flex: 1, minWidth: 0 } },
              h("div", { style: { fontSize: 13, overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" } }, item.names.join(", ")),
              h("div", { style: muted }, `${item.version} → ${item.latest} · ${item.file}`),
            ),
            h(ui.Button, { size: "sm", variant: "secondary", disabled: busy, "aria-label": sdk.t("updates.one", { name: item.names[0] }), onClick: () => update([item]) }, sdk.t("updates.update")),
          ),
        ),
      ),
    );
  };
}
