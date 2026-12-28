// The Builds window: what GitHub Actions and GitLab CI ran for the project's repositories. The
// builds on the left; the chosen one's jobs and the log of one of them on the right, at its first
// error. Failed jobs are run again and a running build is stopped from there.
//
// It asks the plugin's code (backend/src/lib.rs): `repositories`, `builds {root, remote,
// current}`, `build {root, remote, build}`, `buildLog {.., job}`, `buildAgain`, `buildStop` and
// `signIn`.
import { defineShared } from "./shared.js";

const TONE = { success: "success", failed: "danger", running: "info", queued: "neutral", waiting: "warning", cancelled: "neutral", skipped: "neutral" };
const GOING = new Set(["queued", "running"]);
/** How often a build that still runs is asked about, signed in: without, the services allow few requests. */
const EVERY_MS = 10_000;

export default function define(sdk) {
  const { React, ui } = sdk;
  const h = React.createElement;
  const { useCallback, useEffect, useMemo, useRef, useState } = React;
  const { failure, formatDate, keyOf, centered, muted, toolbar, SignIn } = defineShared(sdk);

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
      log.lines.map((l, index) => h("div", { key: index, ref: index === at ? first : undefined, style: { whiteSpace: "pre", minHeight: 18, ...LINE_STYLE[l.kind] } }, l.text)),
    );
  }

  function Detail({ repository, id, onChanged }) {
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

  return function BuildsWindow() {
    const [listed, setListed] = useState(null);
    const [error, setError] = useState(null);
    const [chosen, setChosen] = useState(null);
    const [current, setCurrent] = useState(true);
    const [found, setFound] = useState(null);
    const [buildsError, setBuildsError] = useState(null);
    const [selected, setSelected] = useState(null);
    const [signingIn, setSigningIn] = useState(false);
    const [notice, setNotice] = useState(null);

    // Also what Refresh does: the user may have signed in elsewhere.
    const load = useCallback(() => {
      setError(null);
      sdk.backend
        .call("repositories")
        .then((answer) => {
          setListed(answer);
          setChosen((key) => (answer.repositories.some((r) => keyOf(r) === key) ? key : answer.repositories[0] ? keyOf(answer.repositories[0]) : null));
        })
        .catch((e) => setError(failure(e)));
    }, []);
    useEffect(load, [load]);

    const repository = useMemo(() => (listed ? listed.repositories.find((r) => keyOf(r) === chosen) || null : null), [listed, chosen]);
    const asked = useRef(0);
    const list = useCallback(() => {
      if (!repository) return;
      const mine = ++asked.current;
      sdk.backend
        .call("builds", { root: repository.root, remote: repository.remote, current })
        .then((answer) => {
          if (mine !== asked.current) return;
          setFound(answer);
          setBuildsError(null);
          setSelected((id) => (answer.builds.some((b) => b.id === id) ? id : answer.builds[0] ? answer.builds[0].id : null));
        })
        .catch((e) => mine === asked.current && setBuildsError(failure(e)));
    }, [repository, current]);
    useEffect(() => {
      setFound(null);
      setBuildsError(null);
      list();
    }, [list]);

    if (error) return h(ui.Empty, { title: error });
    if (!listed) return h("div", { style: centered }, h(ui.Spinner, null));
    if (!repository) return h(ui.Empty, { title: sdk.t("pulls.noRepository.title"), description: sdk.t("pulls.noRepository.description") });

    const head = h(
      "div",
      { style: toolbar },
      listed.repositories.length > 1
        ? h(ui.Select, {
            size: "sm",
            value: chosen,
            onValueChange: setChosen,
            "aria-label": sdk.t("pulls.repository"),
            options: listed.repositories.map((r) => ({ value: keyOf(r), label: `${r.name} · ${r.remote} (${r.host}/${r.project})` })),
          })
        : h("span", { style: { fontSize: 12 } }, `${repository.host}/${repository.project}`),
      h(ui.Checkbox, { checked: current, onCheckedChange: setCurrent, label: found && found.branch ? sdk.t("builds.onlyBranch", { branch: found.branch }) : sdk.t("builds.onlyCurrent") }),
      h(ui.Button, { size: "sm", variant: "ghost", onClick: load }, sdk.t("pulls.refresh")),
      h("span", { style: { flex: 1 } }),
      notice ? h("span", { style: muted }, notice) : null,
      repository.signedIn ? null : h(ui.Button, { size: "sm", disabled: signingIn, onClick: () => setSigningIn(true) }, sdk.t("pulls.signIn", { host: repository.host })),
    );
    const form = signingIn
      ? h(SignIn, {
          repository,
          onCancel: () => setSigningIn(false),
          onDone: (login) => {
            setSigningIn(false);
            setNotice(sdk.t("pulls.signedIn", { host: repository.host, login }));
            load();
          },
        })
      : null;

    let rows;
    if (buildsError) rows = h(ui.Empty, { title: buildsError });
    else if (found === null) rows = h("div", { style: centered }, h(ui.Spinner, null));
    else if (found.builds.length === 0) rows = h(ui.Empty, { title: sdk.t(current ? "builds.noneHere" : "builds.none") });
    else
      rows = found.builds.map((build) =>
        h(
          "div",
          { key: build.id, role: "option", "aria-selected": selected === build.id, onClick: () => setSelected(build.id), style: { padding: "6px 10px", borderBottom: line, cursor: "default", background: selected === build.id ? "var(--df-active)" : undefined } },
          h("div", { style: { display: "flex", alignItems: "center", gap: 8 } }, h(Dot, { state: build.state }), h("span", { style: { ...cut, flex: 1, minWidth: 0, fontSize: 13 }, title: build.title || build.name }, build.title || build.name || build.revision.slice(0, 8))),
          h("div", { style: { ...muted, ...cut, marginTop: 2, marginLeft: 16 } }, [`#${build.number}`, build.title ? build.name : "", build.branch, formatDate(build.created)].filter(Boolean).join(" · ")),
        ),
      );

    return h(
      "div",
      { style: { display: "flex", flexDirection: "column", height: "100%" } },
      head,
      form,
      h(
        "div",
        { style: { display: "flex", flex: 1, minHeight: 0 } },
        h("div", { role: "listbox", "aria-label": sdk.t("toolwindow.builds"), style: { width: "30%", minWidth: 200, overflow: "auto", borderRight: line } }, rows),
        h("div", { style: { flex: 1, minWidth: 0 } }, selected === null || found === null ? null : h(Detail, { key: `${chosen}#${selected}`, repository, id: selected, onChanged: list })),
      ),
    );
  };
}
