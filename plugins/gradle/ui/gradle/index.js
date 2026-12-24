// The Gradle tool window: the project's builds, each with its Gradle projects, their tasks by
// group and their dependencies as Gradle resolved them. A UI module: the host passes its React
// and components; styling uses them and the design variables (`var(--df-…)`).
//
// A task runs in the run console on a double click or Enter (`runTask`).
// What it shows comes from the plugin's code (backend/src/window.rs) through `backend.call`:
// `view`, `reimport`, `setOffline {offline}`, `runTask {build, task}`. The code says
// `changed {project}` when an import starts or ends.

import { defineUpdates } from "./updates.js";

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

  /** A Gradle project's name as the tree shows it: the build's name for the root project. */
  function projectName(build, module) {
    return module.path === ":" ? build.name : module.path;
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
    const several = view.builds.length > 1;
    view.builds.forEach((build, b) => {
      const buildId = `build:${b}`;
      let depth = 0;
      if (several) {
        const open = expanded.has(buildId);
        rows.push({ id: buildId, depth: 0, kind: "build", text: build.name, detail: build.gradleVersion, title: build.root, expandable: true, open });
        if (!open) return;
        depth = 1;
      }
      if (!build.resolved) return note(`${buildId}/note`, depth, sdk.t("gradle.unresolved"));
      build.modules.forEach((module, m) => {
        const base = `${buildId}/module:${m}`;
        const open = expanded.has(base);
        rows.push({
          id: base,
          depth,
          kind: "module",
          text: projectName(build, module),
          detail: !several && module.path === ":" ? build.gradleVersion : null,
          title: module.dir,
          expandable: true,
          open,
        });
        if (!open) return;
        group(`${base}/tasks`, depth + 1, sdk.t("gradle.tasks"), (inner) => {
          if (module.tasks === null) return note(`${base}/tasks/note`, inner, sdk.t("gradle.unresolved"));
          if (module.tasks.length === 0) return note(`${base}/tasks/none`, inner, sdk.t("gradle.none"));
          for (const tasks of module.tasks) {
            const name = tasks.group === "other" ? sdk.t("gradle.group.other") : tasks.group;
            group(`${base}/tasks/${tasks.group}`, inner, name, (taskDepth) => {
              for (const task of tasks.tasks) {
                rows.push({
                  id: `${base}/task/${task.path}`,
                  depth: taskDepth,
                  kind: "task",
                  text: task.name,
                  title: task.description || task.path,
                  run: { build: build.root, task: task.path },
                });
              }
            });
          }
        });
        group(`${base}/dependencies`, depth + 1, sdk.t("gradle.dependencies"), (inner) => {
          if (module.dependencies.length === 0) return note(`${base}/dependencies/none`, inner, sdk.t("gradle.none"));
          module.dependencies.forEach((dependency, d) => {
            rows.push({
              id: `${base}/dependencies/${d}`,
              depth: inner,
              kind: "dependency",
              text: dependency.name,
              detail: [dependency.kind === "project" ? sdk.t("gradle.project") : dependency.version, dependency.scope && dependency.scope !== "compile" ? dependency.scope : null]
                .filter(Boolean)
                .join(" · "),
            });
          });
        });
      });
    });
    return rows;
  }

  function Row({ row, active, onToggle, onPick, onRun }) {
    const muted = row.kind === "note";
    return h(
      "div",
      {
        id: `gradle-row-${row.id}`,
        role: "treeitem",
        "aria-level": row.depth + 1,
        "aria-expanded": row.expandable ? row.open : undefined,
        "aria-selected": active,
        title: row.title,
        onMouseDown: () => onPick(row),
        onClick: () => (row.expandable ? onToggle(row) : undefined),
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
      h("span", { style: { overflow: "hidden", textOverflow: "ellipsis", fontWeight: row.kind === "module" || row.kind === "build" ? 500 : 400 } }, row.text),
      row.detail ? h("span", { style: { fontSize: 12, color: "var(--df-fg-subtle)", overflow: "hidden", textOverflow: "ellipsis" } }, row.detail) : null,
    );
  }

  const Updates = defineUpdates(sdk, failure);

  return function GradleWindow() {
    const [updates, setUpdates] = useState(false);
    const [view, setView] = useState(null);
    const [error, setError] = useState(null);
    const [busy, setBusy] = useState(false);
    const [expanded, setExpanded] = useState(() => new Set(["build:0", "build:0/module:0", "build:0/module:0/tasks"]));
    const [activeId, setActiveId] = useState(null);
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

    const call = useCallback(
      (method, params) => {
        setBusy(true);
        sdk.backend
          .call(method, params)
          .then(load, (failed) => setError(failure(failed)))
          .finally(() => setBusy(false));
      },
      [load],
    );

    /** Runs a task of a build in the run console. */
    const runTask = useCallback((run) => {
      sdk.backend.call("runTask", run).then(
        () => setError(null),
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
          if (row.run) runTask(row.run);
          else if (row.expandable) toggle(row);
          return;
        default:
      }
    };

    const empty = !view || view.builds.length === 0;
    const toolbar = h(
      "div",
      { style: { display: "flex", alignItems: "center", gap: 8, padding: "4px 8px", borderBottom: "1px solid var(--df-border)", flexShrink: 0 } },
      h(ui.Button, { size: "sm", variant: "ghost", disabled: empty || busy, onClick: () => call("reimport") }, sdk.t("gradle.reimport")),
      h(ui.Switch, {
        size: "sm",
        checked: Boolean(view && view.offline),
        disabled: empty || busy,
        onCheckedChange: (offline) => call("setOffline", { offline }),
        label: sdk.t("gradle.offline"),
      }),
      h(ui.Button, { size: "sm", variant: "ghost", disabled: empty, "aria-pressed": updates, onClick: () => setUpdates((on) => !on) }, sdk.t(updates ? "updates.back" : "updates.title")),
      view && view.importing
        ? h(
            "span",
            { style: { display: "inline-flex", alignItems: "center", gap: 6, marginLeft: "auto", fontSize: 12, color: "var(--df-fg-muted)" } },
            h(ui.Spinner, null),
            sdk.t("gradle.importing"),
          )
        : null,
    );

    let body;
    if (error && !view) {
      body = h(ui.Empty, { title: sdk.t("gradle.failed"), description: error, action: h(ui.Button, { size: "sm", onClick: load }, sdk.t("gradle.retry")) });
    } else if (!view) {
      body = h("div", { style: { display: "flex", flex: 1, alignItems: "center", justifyContent: "center", color: "var(--df-fg-muted)" } }, h(ui.Spinner, null));
    } else if (view.builds.length === 0) {
      body = h(ui.Empty, { title: sdk.t("gradle.empty.title"), description: sdk.t("gradle.empty.description") });
    } else if (updates) {
      body = h(Updates);
    } else {
      body = h(
        "div",
        {
          ref: treeRef,
          role: "tree",
          tabIndex: 0,
          "aria-label": sdk.t("toolwindow.gradle"),
          "aria-activedescendant": activeIndex >= 0 ? `gradle-row-${rows[activeIndex].id}` : undefined,
          onKeyDown,
          style: { flex: 1, minHeight: 0, overflow: "auto", outline: "none", padding: "4px 0" },
        },
        rows.map((row) => h(Row, { key: row.id, row, active: row.id === activeId, onToggle: toggle, onPick: (picked) => setActiveId(picked.id), onRun: runTask })),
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
