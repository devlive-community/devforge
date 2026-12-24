// The dependency analyzer: for one module, every artifact its dependency tree reaches, those in
// conflict (asked for in versions Maven did not keep) first. Picking one lists each place the
// tree reaches it from, with the version asked for there and what Maven made of it.
//
// What it shows comes from the plugin's code through `backend.call`: `view` for the modules,
// `analyze {pom}` for one module (backend/src/analyze.rs; `null` until Maven has resolved the
// project). The code says `changed {project}` when a full import starts or ends.

import { defineUpdates } from "./updates.js";

export default function define(sdk) {
  const { React, ui } = sdk;
  const h = React.createElement;
  const { useCallback, useEffect, useMemo, useState } = React;

  const ROW = 24;

  function failure(error) {
    const code = (error && error.code) || "unknown";
    const key = `error.${code}`;
    const text = sdk.t(key, (error && error.params) || {});
    return text === key ? sdk.t("error.unknown", { code }) : text;
  }

  const Updates = defineUpdates(sdk, failure);

  /** What Maven made of one occurrence. */
  function outcome(occurrence) {
    if (occurrence.omitted && occurrence.omitted !== occurrence.version) return sdk.t("analyzer.omittedConflict", { version: occurrence.omitted });
    if (occurrence.omitted) return sdk.t("analyzer.omittedDuplicate");
    if (occurrence.managedFrom) return sdk.t("analyzer.managed", { version: occurrence.managedFrom });
    return sdk.t("analyzer.kept");
  }

  const muted = { fontSize: 12, color: "var(--df-fg-subtle)" };

  function ArtifactRow({ artifact, active, onPick }) {
    return h(
      "div",
      {
        role: "option",
        "aria-selected": active,
        onMouseDown: () => onPick(artifact.name),
        style: {
          display: "flex",
          alignItems: "center",
          gap: 6,
          height: ROW,
          padding: "0 8px",
          fontSize: 13,
          whiteSpace: "nowrap",
          cursor: "default",
          background: active ? "var(--df-active)" : "transparent",
        },
      },
      h("span", { style: { overflow: "hidden", textOverflow: "ellipsis" } }, artifact.name),
      h("span", { style: muted }, artifact.kept),
      artifact.conflict ? h(ui.Badge, { tone: "warning" }, sdk.t("analyzer.conflict", { count: artifact.versions.length })) : null,
    );
  }

  function Details({ artifact, onExclude }) {
    if (!artifact) {
      return h("div", { style: { padding: 12, ...muted } }, sdk.t("analyzer.pick"));
    }
    return h(
      "div",
      { style: { flex: 1, minHeight: 0, overflow: "auto", padding: "8px 12px", display: "flex", flexDirection: "column", gap: 10 } },
      h(
        "div",
        { style: { display: "flex", alignItems: "baseline", gap: 8 } },
        h("span", { style: { fontSize: 13, fontWeight: 500 } }, artifact.name),
        h("span", { style: muted }, sdk.t("analyzer.keptVersion", { version: artifact.kept })),
      ),
      artifact.occurrences.map((occurrence, index) =>
        h(
          "div",
          { key: index, style: { display: "flex", flexDirection: "column", gap: 2, fontSize: 12 } },
          h(
            "div",
            { style: { display: "flex", gap: 8, alignItems: "baseline" } },
            h("span", { style: { fontWeight: 500, color: occurrence.omitted && occurrence.omitted !== occurrence.version ? "var(--df-warning)" : "var(--df-fg)" } }, occurrence.version),
            h("span", { style: muted }, [occurrence.scope, outcome(occurrence)].filter(Boolean).join(" · ")),
            occurrence.path.length > 0
              ? h(ui.Button, { size: "sm", variant: "ghost", title: sdk.t("analyzer.excludeHint", { from: occurrence.path[0] }), onClick: () => onExclude(artifact.name, occurrence.path[0]) }, sdk.t("analyzer.exclude"))
              : null,
          ),
          h(
            "div",
            { style: { ...muted, whiteSpace: "normal", wordBreak: "break-all" } },
            occurrence.path.length === 0 ? sdk.t("analyzer.direct") : sdk.t("analyzer.via", { path: occurrence.path.join(" → ") }),
          ),
        ),
      ),
    );
  }

  return function DependencyAnalyzer() {
    const [modules, setModules] = useState(null);
    const [pom, setPom] = useState(null);
    const [analysis, setAnalysis] = useState(undefined);
    const [error, setError] = useState(null);
    const [show, setShow] = useState("conflicts");
    const [search, setSearch] = useState("");
    const [picked, setPicked] = useState(null);

    const loadModules = useCallback(() => {
      sdk.backend.call("view").then(
        (view) => {
          setModules(view.modules);
          setPom((current) => (view.modules.some((m) => m.pom === current) ? current : view.modules.length > 0 ? view.modules[0].pom : null));
          setError(null);
        },
        (failed) => setError(failure(failed)),
      );
    }, []);

    const loadAnalysis = useCallback(() => {
      if (!pom) return;
      sdk.backend.call("analyze", { pom }).then(
        (next) => {
          setAnalysis(next);
          setError(null);
        },
        (failed) => setError(failure(failed)),
      );
    }, [pom]);

    /** Leaves an artifact out of what the module's dependency `from` brings. */
    const exclude = useCallback(
      async (name, from) => {
        try {
          await sdk.applyChanges(await sdk.backend.call("exclude", { pom, from, name }));
          setError(null);
        } catch (failed) {
          setError(failure(failed));
        }
      },
      [pom],
    );

    useEffect(() => {
      loadModules();
      return sdk.backend.on("changed", loadModules);
    }, [loadModules]);

    useEffect(() => {
      setAnalysis(undefined);
      loadAnalysis();
      return sdk.backend.on("changed", loadAnalysis);
    }, [loadAnalysis]);

    const artifacts = useMemo(() => {
      if (!analysis) return [];
      const words = search.toLowerCase().split(/\s+/).filter(Boolean);
      return analysis.artifacts.filter(
        (artifact) => (show === "all" || artifact.conflict) && words.every((word) => artifact.name.toLowerCase().includes(word)),
      );
    }, [analysis, show, search]);
    const conflicts = analysis ? analysis.artifacts.filter((a) => a.conflict).length : 0;
    const current = artifacts.find((a) => a.name === picked) || null;

    const toolbar = h(
      "div",
      { style: { display: "flex", alignItems: "center", gap: 6, padding: "4px 8px", borderBottom: "1px solid var(--df-border)", flexShrink: 0 } },
      modules && modules.length > 0
        ? h(ui.Select, {
            size: "sm",
            value: pom || "",
            onValueChange: (value) => {
              setPom(value);
              setPicked(null);
            },
            options: modules.map((m) => ({ value: m.pom, label: m.displayName })),
            "aria-label": sdk.t("analyzer.module"),
          })
        : null,
      h(ui.Select, {
        size: "sm",
        value: show,
        onValueChange: setShow,
        options: [
          { value: "conflicts", label: sdk.t("analyzer.showConflicts", { count: conflicts }) },
          { value: "all", label: sdk.t("analyzer.showAll") },
          { value: "updates", label: sdk.t("updates.title") },
        ],
        "aria-label": sdk.t("analyzer.show"),
      }),
      show === "updates" ? null : h(ui.Input, { size: "sm", value: search, onValueChange: setSearch, placeholder: sdk.t("analyzer.search"), "aria-label": sdk.t("analyzer.search") }),
    );

    let body;
    if (error && !modules) {
      body = h(ui.Empty, { title: sdk.t("maven.failed"), description: error, action: h(ui.Button, { size: "sm", onClick: loadModules }, sdk.t("maven.retry")) });
    } else if (modules && modules.length === 0) {
      body = h(ui.Empty, { title: sdk.t("maven.empty.title"), description: sdk.t("maven.empty.description") });
    } else if (modules && show === "updates") {
      body = h(Updates);
    } else if (analysis === null) {
      body = h(ui.Empty, { title: sdk.t("analyzer.unresolved") });
    } else if (!modules || analysis === undefined) {
      body = h("div", { style: { display: "flex", flex: 1, alignItems: "center", justifyContent: "center" } }, h(ui.Spinner, null));
    } else if (artifacts.length === 0) {
      body = h(ui.Empty, { title: show === "conflicts" && !search ? sdk.t("analyzer.noConflicts") : sdk.t("analyzer.nothing") });
    } else {
      body = h(
        "div",
        { style: { display: "flex", flex: 1, minHeight: 0 } },
        h(
          "div",
          {
            role: "listbox",
            "aria-label": sdk.t("toolwindow.analyzer"),
            style: { width: "45%", minWidth: 220, overflow: "auto", borderRight: "1px solid var(--df-border)", padding: "4px 0" },
          },
          artifacts.map((artifact) => h(ArtifactRow, { key: artifact.name, artifact, active: artifact.name === picked, onPick: setPicked })),
        ),
        h(Details, { artifact: current, onExclude: exclude }),
      );
    }

    return h(
      "div",
      { style: { display: "flex", flexDirection: "column", flex: 1, minHeight: 0, height: "100%" } },
      toolbar,
      error && modules ? h(ui.Banner, { tone: "danger" }, error) : null,
      body,
    );
  };
}
