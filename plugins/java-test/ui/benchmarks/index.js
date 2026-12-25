// The Benchmarks window: what JMH measured in a run, beside the time before.
//
// It asks the plugin's code (backend/src/benchmarks.rs): `benchmarks {run?}` for the runs and one
// run's results, `locate {benchmark}` for where a benchmark is written.

export default function define(sdk) {
  const { React, ui } = sdk;
  const h = React.createElement;
  const { useEffect, useState } = React;

  const line = "1px solid var(--df-border)";
  const cell = { padding: "4px 10px", textAlign: "left", fontSize: 12, borderBottom: line, verticalAlign: "top" };
  const number = { ...cell, textAlign: "right", fontVariantNumeric: "tabular-nums", whiteSpace: "nowrap" };
  const muted = { color: "var(--df-fg-muted)" };
  /** How often to look for a run that ended, in milliseconds. */
  const EVERY = 2000;

  function failure(error) {
    const code = (error && error.code) || "unknown";
    const key = `error.${code}`;
    const text = sdk.t(key, (error && error.params) || {});
    return text === key ? sdk.t("benchmarks.unknown", { code }) : text;
  }

  const language = () => document.documentElement.lang || "en";
  const round = (value) => new Intl.NumberFormat(language(), { maximumSignificantDigits: Math.abs(value) >= 1000 ? 6 : 4 }).format(value);
  const when = (at) => new Intl.DateTimeFormat(language(), { dateStyle: "medium", timeStyle: "medium" }).format(new Date(at));

  const Score = ({ score, error, unit }) => h(React.Fragment, null, round(score), typeof error === "number" ? h("span", { style: muted }, ` ± ${round(error)}`) : null, unit ? h("span", { style: muted }, ` ${unit}`) : null);

  function Change({ row }) {
    const before = row.before;
    if (!before) return h("span", { style: muted }, sdk.t("benchmarks.first"));
    if (typeof before.percent !== "number") return null;
    const change = new Intl.NumberFormat(language(), { style: "percent", maximumFractionDigits: 1, signDisplay: "exceptZero" }).format(before.percent / 100);
    const color = { better: "var(--df-success)", worse: "var(--df-danger)" }[before.verdict] || "var(--df-fg-muted)";
    const text = before.verdict === "unknown" ? change : sdk.t(`benchmarks.${before.verdict}`, { change });
    return h(React.Fragment, null, h("span", { style: { color } }, text), before.jdk !== row.jdk ? h("div", { style: muted }, sdk.t("benchmarks.otherJdk", { jdk: before.jdk || "?" })) : null);
  }

  function Name({ row }) {
    const parts = row.benchmark.split(".");
    const open = () =>
      sdk.backend.call("locate", { benchmark: row.benchmark }).then(
        (place) => sdk.openFile(place.path, place.line ? { line: place.line - 1, from: 0, to: 0 } : undefined),
        (error) => ui.toast({ tone: "danger", title: failure(error) }),
      );
    const params = Object.entries(row.params || {}).map(([name, value]) => `${name}=${value}`);
    return h(
      React.Fragment,
      null,
      h("button", { type: "button", title: row.benchmark, onClick: () => void open(), style: { all: "unset", cursor: "pointer", color: "var(--df-primary)" } }, parts.slice(-2).join(".")),
      params.length > 0 ? h("div", { style: muted }, params.join(", ")) : null,
    );
  }

  return function BenchmarksWindow() {
    const [view, setView] = useState(null);
    const [error, setError] = useState(null);
    // The run looked at; none for the newest.
    const [run, setRun] = useState(null);
    useEffect(() => {
      let live = true;
      let wait = 0;
      const load = () =>
        sdk.backend
          .call("benchmarks", run ? { run } : {})
          .then(
            (next) => {
              if (!live) return;
              setView((shown) => (JSON.stringify(shown) === JSON.stringify(next) ? shown : next));
              setError(null);
            },
            (failed) => live && setError(failure(failed)),
          )
          .finally(() => {
            if (live) wait = setTimeout(load, EVERY);
          });
      void load();
      return () => {
        live = false;
        clearTimeout(wait);
      };
    }, [run]);

    if (error) return h("div", { style: { padding: 8 } }, h(ui.Banner, { tone: "danger" }, error));
    if (!view) return h("div", { style: { padding: 16 } }, h(ui.Spinner));
    if (view.runs.length === 0) return h(ui.Empty, { title: sdk.t("benchmarks.empty"), description: sdk.t("benchmarks.emptyHint") });
    const head = (key, style) => h("th", { scope: "col", style: { ...style, ...muted, fontWeight: 500, position: "sticky", top: 0, background: "var(--df-bg)" } }, sdk.t(`benchmarks.${key}`));
    return h(
      "div",
      { style: { display: "flex", flexDirection: "column", height: "100%" } },
      h(
        "div",
        { style: { padding: 8, borderBottom: line } },
        h(
          "div",
          { style: { width: 300 } },
          h(ui.Select, {
            size: "sm",
            "aria-label": sdk.t("benchmarks.run"),
            value: view.run,
            onValueChange: (id) => setRun(id === view.runs[0].id ? null : id),
            options: view.runs.map((one) => ({ value: one.id, label: `${when(one.at)} · JDK ${one.jdk || "?"}` })),
          }),
        ),
      ),
      h(
        "div",
        { style: { flex: 1, minHeight: 0, overflow: "auto" } },
        h(
          "table",
          { "aria-label": sdk.t("toolwindow.benchmarks"), style: { width: "100%", borderCollapse: "collapse" } },
          h("thead", null, h("tr", null, head("name", cell), head("mode", cell), head("score", number), head("previous", number), head("change", cell))),
          h(
            "tbody",
            null,
            view.rows.map((row, index) =>
              h(
                "tr",
                { key: index },
                h("td", { style: cell }, h(Name, { row })),
                h("td", { style: cell }, row.mode),
                h("td", { style: number }, h(Score, row)),
                h("td", { style: number }, row.before ? h(Score, row.before) : "–"),
                h("td", { style: cell }, h(Change, { row })),
              ),
            ),
          ),
        ),
      ),
    );
  };
}
