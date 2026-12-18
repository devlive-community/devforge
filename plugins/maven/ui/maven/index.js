// The Maven tool window: the project's profiles, then each module with its lifecycle, its build
// plugins and their goals, and its dependencies as Maven resolved them. A UI module: the host
// passes its React and components; styling uses them and the design variables (`var(--df-…)`).
//
// A phase or a goal runs in the run console on a double click or Enter (`runGoal`).
// What it shows comes from the plugin's code (backend/src/window.rs) through `backend.call`:
// `view`, `reimport`, `setOffline {offline}`, `setProfile {id, chosen}`, `downloadSources`,
// `runGoal {pom, module, goals}`. The code says `changed {project}` when a full import starts
// or ends.

export default function define(sdk) {
  const { React, ui } = sdk;
  const h = React.createElement;
  const { useCallback, useEffect, useMemo, useRef, useState } = React;

  const ROW = 24;
  const INDENT = 14;

  /** A message of the plugin for a failed call: its own text for the code, else a general one. */
  function failure(error) {
    const code = (error && error.code) || "unknown";
    const key = `error.${code}`;
    const text = sdk.t(key, (error && error.params) || {});
    return text === key ? sdk.t("error.unknown", { code }) : text;
  }

  function Chevron({ open }) {
    return h(
      "svg",
      {
        width: 12,
        height: 12,
        viewBox: "0 0 12 12",
        "aria-hidden": true,
        style: { flexShrink: 0, transform: open ? "rotate(90deg)" : "none", transition: "transform 120ms" },
      },
      h("path", { d: "M4.5 2.5 8 6l-3.5 3.5", fill: "none", stroke: "currentColor", strokeWidth: 1.4, strokeLinecap: "round", strokeLinejoin: "round" }),
    );
  }

  function dependencyRows(nodes, depth, prefix, rows, expanded) {
    nodes.forEach((node, index) => {
      const id = `${prefix}/${index}`;
      const children = node.children || [];
      const open = expanded.has(id);
      rows.push({
        id,
        depth,
        kind: "dependency",
        text: node.name,
        muted: Boolean(node.omitted),
        detail: [
          node.version,
          node.scope && node.scope !== "compile" ? node.scope : null,
          node.optional ? sdk.t("maven.optional") : null,
          node.omitted ? (node.omitted === node.version ? sdk.t("analyzer.omittedDuplicate") : sdk.t("analyzer.omittedConflict", { version: node.omitted })) : null,
          node.managedFrom ? sdk.t("analyzer.managed", { version: node.managedFrom }) : null,
        ]
          .filter(Boolean)
          .join(" · "),
        expandable: children.length > 0,
        open,
      });
      if (open) dependencyRows(children, depth + 1, id, rows, expanded);
    });
  }

  /** The rows on screen: every node whose parents are all open. */
  function rowsOf(view, expanded) {
    const rows = [];
    const group = (id, depth, text, fill) => {
      const open = expanded.has(id);
      rows.push({ id, depth, kind: "group", text, expandable: true, open });
      if (open) fill(depth + 1);
    };
    const note = (id, depth, text) => rows.push({ id, depth, kind: "note", text });
    if (view.profiles.length > 0) {
      group("profiles", 0, sdk.t("maven.profiles"), (depth) => {
        for (const profile of view.profiles) {
          rows.push({ id: `profile:${profile.id}`, depth, kind: "profile", text: profile.id, profile });
        }
      });
    }
    view.modules.forEach((module, m) => {
      const base = `module:${m}`;
      const open = expanded.has(base);
      rows.push({
        id: base,
        depth: 0,
        kind: "module",
        text: module.displayName,
        detail: module.version,
        problems: module.problems,
        expandable: true,
        open,
      });
      if (!open) return;
      group(`${base}/lifecycle`, 1, sdk.t("maven.lifecycle"), (depth) => {
        for (const phase of view.lifecycle) rows.push({ id: `${base}/lifecycle/${phase}`, depth, kind: "phase", text: phase, run: { module, goals: phase } });
      });
      group(`${base}/plugins`, 1, sdk.t("maven.plugins"), (depth) => {
        if (module.plugins === null) return note(`${base}/plugins/note`, depth, sdk.t("maven.unresolved"));
        if (module.plugins.length === 0) return note(`${base}/plugins/none`, depth, sdk.t("maven.none"));
        module.plugins.forEach((plugin, p) => {
          const id = `${base}/plugins/${p}`;
          const pluginOpen = expanded.has(id);
          rows.push({ id, depth, kind: "plugin", text: plugin.prefix, detail: plugin.version, title: plugin.name, expandable: plugin.goals.length > 0, open: pluginOpen });
          if (pluginOpen) {
            for (const goal of plugin.goals) {
              const goals = `${plugin.prefix}:${goal}`;
              rows.push({ id: `${id}/${goal}`, depth: depth + 1, kind: "goal", text: goals, run: { module, goals } });
            }
          }
        });
      });
      group(`${base}/dependencies`, 1, sdk.t("maven.dependencies"), (depth) => {
        if (module.dependencies === null) return note(`${base}/dependencies/note`, depth, sdk.t("maven.unresolved"));
        if (module.dependencies.length === 0) return note(`${base}/dependencies/none`, depth, sdk.t("maven.none"));
        dependencyRows(module.dependencies, depth, `${base}/dependencies`, rows, expanded);
      });
    });
    return rows;
  }

  function Row({ row, active, onToggle, onProfile, onPick, onRun }) {
    const profile = row.profile;
    const muted = row.kind === "note" || row.muted;
    return h(
      "div",
      {
        id: `maven-row-${row.id}`,
        role: "treeitem",
        "aria-level": row.depth + 1,
        "aria-expanded": row.expandable ? row.open : undefined,
        "aria-selected": active,
        title: row.title,
        onMouseDown: () => onPick(row),
        onClick: () => (row.expandable ? onToggle(row) : profile ? onProfile(profile) : undefined),
        onDoubleClick: () => (row.run ? onRun(row.run) : undefined),
        style: {
          display: "flex",
          alignItems: "center",
          gap: 6,
          height: ROW,
          paddingLeft: 8 + row.depth * INDENT,
          paddingRight: 8,
          fontSize: 13,
          cursor: "default",
          whiteSpace: "nowrap",
          color: muted ? "var(--df-fg-subtle)" : "var(--df-fg)",
          background: active ? "var(--df-active)" : "transparent",
        },
      },
      row.expandable
        ? h("span", { style: { display: "inline-flex", color: "var(--df-fg-muted)" } }, h(Chevron, { open: row.open }))
        : h("span", { style: { width: 12, flexShrink: 0 } }),
      profile
        ? h(
            "span",
            { onClick: (event) => event.stopPropagation(), style: { display: "inline-flex" } },
            h(ui.Checkbox, {
              checked: profile.chosen === null ? profile.active : profile.chosen,
              onCheckedChange: () => onProfile(profile),
              label: profile.id,
            }),
          )
        : h("span", { style: { overflow: "hidden", textOverflow: "ellipsis", fontWeight: row.kind === "module" ? 500 : 400 } }, row.text),
      profile && profile.chosen !== null
        ? h("span", { style: { fontSize: 11, color: "var(--df-fg-subtle)" } }, sdk.t("maven.profile.manual"))
        : null,
      row.detail ? h("span", { style: { fontSize: 12, color: "var(--df-fg-subtle)", overflow: "hidden", textOverflow: "ellipsis" } }, row.detail) : null,
      row.problems > 0 ? h(ui.Badge, { tone: "warning" }, sdk.t("maven.problems", { count: row.problems })) : null,
    );
  }

  return function MavenWindow() {
    const [view, setView] = useState(null);
    const [error, setError] = useState(null);
    const [busy, setBusy] = useState(false);
    const [expanded, setExpanded] = useState(() => new Set(["profiles", "module:0"]));
    const [activeId, setActiveId] = useState(null);
    // What "Download sources" said: how many it asked for, or that none was missing.
    const [sourcesNote, setSourcesNote] = useState(null);
    const treeRef = useRef(null);

    const load = useCallback(() => {
      sdk.backend.call("view").then(
        (next) => {
          setView(next);
          setError(null);
        },
        (failed) => setError(failure(failed)),
      );
    }, []);

    useEffect(() => {
      load();
      return sdk.backend.on("changed", load);
    }, [load]);

    const run = useCallback(
      (method, params) => {
        setBusy(true);
        sdk.backend
          .call(method, params)
          .then(load, (failed) => setError(failure(failed)))
          .finally(() => setBusy(false));
      },
      [load],
    );

    /** Runs a phase or goal of a module in the run console. */
    const runGoal = useCallback(({ module, goals }) => {
      sdk.backend.call("runGoal", { pom: module.pom, module: module.displayName, goals }).then(
        () => setError(null),
        (failed) => setError(failure(failed)),
      );
    }, []);

    const downloadSources = useCallback(() => {
      sdk.backend.call("downloadSources").then(
        ({ count }) => setSourcesNote(count === 0 ? sdk.t("maven.sources.complete") : sdk.t("maven.sources.started", { count })),
        (failed) => setError(failure(failed)),
      );
    }, []);

    const rows = useMemo(() => (view ? rowsOf(view, expanded) : []), [view, expanded]);
    const activeIndex = rows.findIndex((row) => row.id === activeId);

    const toggle = useCallback((row) => {
      setExpanded((current) => {
        const next = new Set(current);
        if (next.has(row.id)) next.delete(row.id);
        else next.add(row.id);
        return next;
      });
    }, []);

    /** Flips the profile; back to Maven's own choice when that is what the user now wants. */
    const flipProfile = useCallback(
      (profile) => {
        const wanted = !(profile.chosen === null ? profile.active : profile.chosen);
        run("setProfile", { id: profile.id, chosen: wanted === profile.active && profile.chosen !== null ? null : wanted });
      },
      [run],
    );

    useEffect(() => {
      if (activeIndex < 0 || !treeRef.current) return;
      const top = activeIndex * ROW;
      const box = treeRef.current;
      if (top < box.scrollTop) box.scrollTop = top;
      else if (top + ROW > box.scrollTop + box.clientHeight) box.scrollTop = top + ROW - box.clientHeight;
    }, [activeIndex]);

    const onKeyDown = (event) => {
      if (rows.length === 0) return;
      const index = activeIndex < 0 ? 0 : activeIndex;
      const row = rows[index];
      const move = (to) => {
        event.preventDefault();
        setActiveId(rows[Math.max(0, Math.min(rows.length - 1, to))].id);
      };
      switch (event.key) {
        case "ArrowDown":
          return move(activeIndex < 0 ? 0 : index + 1);
        case "ArrowUp":
          return move(index - 1);
        case "Home":
          return move(0);
        case "End":
          return move(rows.length - 1);
        case "ArrowRight":
          event.preventDefault();
          if (row.expandable && !row.open) toggle(row);
          else if (row.open) move(index + 1);
          return;
        case "ArrowLeft": {
          event.preventDefault();
          if (row.expandable && row.open) return toggle(row);
          for (let i = index - 1; i >= 0; i--) {
            if (rows[i].depth < row.depth) return setActiveId(rows[i].id);
          }
          return;
        }
        case "Enter":
        case " ":
          event.preventDefault();
          if (row.profile) flipProfile(row.profile);
          else if (row.run) runGoal(row.run);
          else if (row.expandable) toggle(row);
          return;
        default:
      }
    };

    const toolbar = h(
      "div",
      { style: { display: "flex", alignItems: "center", gap: 8, padding: "4px 8px", borderBottom: "1px solid var(--df-border)", flexShrink: 0 } },
      h(ui.Button, { size: "sm", variant: "ghost", disabled: !view || view.modules.length === 0 || busy, onClick: () => run("reimport") }, sdk.t("maven.reimport")),
      h(ui.Switch, {
        size: "sm",
        checked: Boolean(view && view.offline),
        disabled: !view || view.modules.length === 0 || busy,
        onCheckedChange: (offline) => run("setOffline", { offline }),
        label: sdk.t("maven.offline"),
      }),
      h(ui.Button, { size: "sm", variant: "ghost", disabled: !view || view.modules.length === 0, onClick: downloadSources }, sdk.t("maven.sources.download")),
      sourcesNote ? h("span", { style: { fontSize: 12, color: "var(--df-fg-muted)" } }, sourcesNote) : null,
      view && view.importing
        ? h(
            "span",
            { style: { display: "inline-flex", alignItems: "center", gap: 6, marginLeft: "auto", fontSize: 12, color: "var(--df-fg-muted)" } },
            h(ui.Spinner, null),
            sdk.t("maven.resolving"),
          )
        : null,
    );

    let body;
    if (error && !view) {
      body = h(ui.Empty, { title: sdk.t("maven.failed"), description: error, action: h(ui.Button, { size: "sm", onClick: load }, sdk.t("maven.retry")) });
    } else if (!view) {
      body = h("div", { style: { display: "flex", flex: 1, alignItems: "center", justifyContent: "center", color: "var(--df-fg-muted)" } }, h(ui.Spinner, null));
    } else if (view.modules.length === 0) {
      body = h(ui.Empty, { title: sdk.t("maven.empty.title"), description: sdk.t("maven.empty.description") });
    } else {
      body = h(
        "div",
        {
          ref: treeRef,
          role: "tree",
          tabIndex: 0,
          "aria-label": sdk.t("toolwindow.maven"),
          "aria-activedescendant": activeIndex >= 0 ? `maven-row-${rows[activeIndex].id}` : undefined,
          onKeyDown,
          style: { flex: 1, minHeight: 0, overflow: "auto", outline: "none", padding: "4px 0" },
        },
        rows.map((row) => h(Row, { key: row.id, row, active: row.id === activeId, onToggle: toggle, onProfile: flipProfile, onPick: (picked) => setActiveId(picked.id), onRun: runGoal })),
      );
    }

    return h(
      "div",
      { style: { display: "flex", flexDirection: "column", flex: 1, minHeight: 0, height: "100%" } },
      toolbar,
      error && view ? h(ui.Banner, { tone: "danger" }, error) : null,
      body,
    );
  };
}
