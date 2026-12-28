// One build: its jobs and the log of one of them, at its first error, where the files it names
// open. Failed jobs are run again and a running build is stopped from here. Shown by the Builds
// window and by a pull request's checks.
//
// It asks the plugin's code (backend/src/lib.rs): `build {root, remote, build}`, `buildLog {..,
// job}`, `buildAgain` and `buildStop`.

const TONE = { success: "success", failed: "danger", running: "info", queued: "neutral", waiting: "warning", cancelled: "neutral", skipped: "neutral" };
const GOING = new Set(["queued", "running"]);
/** How often a build that still runs is asked about, signed in: without, the services allow few requests. */
const EVERY_MS = 10_000;

/** @param shared what defineShared gives. */
export function defineBuild(sdk, shared) {
  const { React, ui } = sdk;
  const h = React.createElement;
  const { useCallback, useEffect, useRef, useState } = React;
  const { failure, centered, muted, toolbar } = shared;

  const line = "1px solid var(--df-border)";
  const cut = { overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" };
  const LINE_STYLE = {
    error: { color: "var(--df-danger)" },
    warning: { color: "var(--df-warning)" },
    group: { color: "var(--df-fg-muted)", fontWeight: 600 },
  };

  const Dot = ({ state }) => {
    const color = { success: "var(--df-success)", failed: "var(--df-danger)", running: "var(--df-primary)", waiting: "var(--df-warning)" }[state] || "var(--df-fg-muted)";
    return h("span", { role: "img", "aria-label": sdk.t(`builds.state.${state}`), title: sdk.t(`builds.state.${state}`), style: { width: 8, height: 8, borderRadius: 4, flexShrink: 0, background: color } });
  };

  /** How long something took or has taken so far, such as `2:05`. */
  const lasted = (from, to) => {
    const start = Date.parse(from);
    const seconds = Math.round(((to ? Date.parse(to) : Date.now()) - start) / 1000);
    if (!Number.isFinite(seconds) || seconds < 0) return "";
    const two = (n) => String(n).padStart(2, "0");
    const hours = Math.floor(seconds / 3600);
    const minutes = Math.floor(seconds / 60) % 60;
    return hours ? `${hours}:${two(minutes)}:${two(seconds % 60)}` : `${minutes}:${two(seconds % 60)}`;
  };

  /** The text of a log line, where the files it names open in the editor. */
  const linked = (l, root) => {
    const parts = [];
    let done = 0;
    for (const place of l.places) {
      const separator = root.includes("\\") ? "\\" : "/";
      const path = `${root}${separator}${place.path.replaceAll("/", separator)}`;
      const open = () => sdk.openFile(path, place.line ? { line: place.line - 1, from: 0, to: 0 } : undefined);
      parts.push(
        l.text.slice(done, place.from),
        h("button", { key: place.from, type: "button", title: place.path, onClick: open, style: { all: "unset", cursor: "pointer", color: "inherit", textDecoration: "underline", textUnderlineOffset: 2 }, onFocus: (e) => e.currentTarget.matches(":focus-visible") && (e.currentTarget.style.outline = "1px solid var(--df-ring)"), onBlur: (e) => (e.currentTarget.style.outline = "") }, l.text.slice(place.from, place.to)),
      );
      done = place.to;
    }
    return [...parts, l.text.slice(done)];
  };

  /** The log of `job`, read again once the job has moved on. */
  function Log({ repository, job }) {
    const [log, setLog] = useState(null);
    const [error, setError] = useState(null);
    const first = useRef(null);
    const box = useRef(null);
    useEffect(() => {
      let live = true;
      setError(null);
      sdk.backend
        .call("buildLog", { root: repository.root, remote: repository.remote, job: job.id })
        .then((answer) => live && setLog(answer))
        .catch((e) => live && setError(failure(e)));
      return () => {
        live = false;
      };
    }, [repository.root, repository.remote, repository.signedIn, job.id, job.state]);
    useEffect(() => {
      if (!log) return;
      if (first.current) first.current.scrollIntoView({ block: "center" });
      else if (box.current) box.current.scrollTop = box.current.scrollHeight;
    }, [log]);

    if (error) return h(ui.Empty, { title: error });
    if (!log) return h("div", { style: centered }, h(ui.Spinner, null));
    if (log.lines.length === 0) return h(ui.Empty, { title: sdk.t(GOING.has(job.state) ? "builds.logLater" : "builds.logEmpty") });
    const at = log.lines.findIndex((l) => l.kind === "error");
    return h(
      "div",
      { ref: box, role: "log", "aria-label": sdk.t("builds.log", { job: job.name }), tabIndex: 0, style: { height: "100%", overflow: "auto", padding: "6px 10px", fontFamily: "var(--font-mono)", fontSize: 12, lineHeight: "18px", userSelect: "text" } },
      log.cut ? h("div", { style: muted }, sdk.t("builds.logCut")) : null,
      log.lines.map((l, index) => h("div", { key: index, ref: index === at ? first : undefined, style: { whiteSpace: "pre", minHeight: 18, ...LINE_STYLE[l.kind] } }, l.places ? linked(l, log.root) : l.text)),
    );
  }

  function Build({ repository, id, onChanged }) {
    const [detail, setDetail] = useState(null);
    const [error, setError] = useState(null);
    const [chosen, setChosen] = useState(null);
    const [busy, setBusy] = useState(null);

    const load = useCallback(
      () =>
        sdk.backend.call("build", { root: repository.root, remote: repository.remote, build: id }).then((answer) => {
          setDetail(answer);
          setError(null);
          setChosen((now) => {
            if (answer.jobs.some((job) => job.id === now)) return now;
            const shown = answer.jobs.find((job) => job.state === "failed") || answer.jobs.find((job) => job.state === "running") || answer.jobs[0];
            return shown ? shown.id : null;
          });
          return answer;
        }),
      [repository.root, repository.remote, id],
    );
    useEffect(() => {
      load().catch((e) => setError(failure(e)));
    }, [load, repository.signedIn]);

    const going = Boolean(detail && GOING.has(detail.build.state));
    useEffect(() => {
      if (!going || !repository.signedIn) return undefined;
      const timer = setInterval(() => {
        load()
          .then((answer) => !GOING.has(answer.build.state) && onChanged())
          .catch(() => {});
      }, EVERY_MS);
      return () => clearInterval(timer);
    }, [going, repository.signedIn, load, onChanged]);

    if (error) return h(ui.Empty, { title: error });
    if (!detail) return h("div", { style: centered }, h(ui.Spinner, null));
    const { build, jobs } = detail;
    const ask = async (method, done) => {
      setBusy(method);
      try {
        await sdk.backend.call(method, { root: repository.root, remote: repository.remote, build: id });
        ui.toast({ tone: "success", title: sdk.t(done, { number: build.number }) });
        await load();
        onChanged();
      } catch (e) {
        ui.toast({ tone: "danger", title: failure(e) });
      }
      setBusy(null);
    };
    const job = jobs.find((j) => j.id === chosen) || null;
    return h(
      "div",
      { style: { display: "flex", flexDirection: "column", height: "100%", minWidth: 0 } },
      h(
        "div",
        { style: { ...toolbar, flexWrap: "nowrap", padding: "6px 12px", gap: 8 } },
        h("strong", { style: { ...cut, minWidth: 0, fontSize: 13 }, title: build.title || build.name }, build.title || build.name || build.branch, h("span", { style: muted }, ` #${build.number}`)),
        h(ui.Badge, { tone: TONE[build.state] }, sdk.t(`builds.state.${build.state}`)),
        h("span", { style: { flex: 1 } }),
        repository.signedIn && build.state === "failed" ? h(ui.Button, { size: "sm", loading: busy === "buildAgain", disabled: busy !== null, onClick: () => void ask("buildAgain", "builds.startedAgain") }, sdk.t("builds.again")) : null,
        repository.signedIn && going ? h(ui.Button, { size: "sm", loading: busy === "buildStop", disabled: busy !== null, onClick: () => void ask("buildStop", "builds.stopped") }, sdk.t("builds.stop")) : null,
        h(ui.Button, { size: "sm", variant: "ghost", disabled: !build.url, onClick: () => void sdk.openUrl(build.url) }, sdk.t("pulls.openInBrowser")),
      ),
      h(
        "div",
        { style: { display: "flex", flex: 1, minHeight: 0 } },
        h(
          "div",
          { role: "listbox", "aria-label": sdk.t("builds.jobs"), style: { width: 230, flexShrink: 0, overflow: "auto", borderRight: line } },
          jobs.length === 0 ? h(ui.Empty, { title: sdk.t("builds.noJobs") }) : null,
          jobs.map((j) =>
            h(
              "div",
              { key: j.id, role: "option", "aria-selected": j.id === chosen, onClick: () => setChosen(j.id), style: { padding: "5px 10px", cursor: "default", background: j.id === chosen ? "var(--df-active)" : undefined } },
              h("div", { style: { display: "flex", alignItems: "center", gap: 8 } }, h(Dot, { state: j.state }), h("span", { style: { ...cut, flex: 1, minWidth: 0, fontSize: 13 }, title: j.name }, j.name), h("span", { style: muted }, j.started ? lasted(j.started, j.ended) : "")),
              j.stage || j.failedStep ? h("div", { style: { ...muted, ...cut, marginLeft: 16 }, title: j.failedStep || j.stage }, j.failedStep ? sdk.t("builds.failedAt", { step: j.failedStep }) : j.stage) : null,
            ),
          ),
        ),
        h("div", { style: { flex: 1, minWidth: 0 } }, job ? h(Log, { key: job.id, repository, job }) : null),
      ),
    );
  }

  return { Dot, Build };
}
