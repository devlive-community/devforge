// The Builds window: what GitHub Actions and GitLab CI ran for the project's repositories. The
// builds on the left, the chosen one on the right (see build.js).
//
// It asks the plugin's code (backend/src/lib.rs): `repositories`, `builds {root, remote,
// current}` and `signIn`.
import { defineBuild } from "./build.js";
import { defineShared } from "./shared.js";

export default function define(sdk) {
  const { React, ui } = sdk;
  const h = React.createElement;
  const { useCallback, useEffect, useMemo, useRef, useState } = React;
  const shared = defineShared(sdk);
  const { failure, formatDate, keyOf, centered, muted, toolbar, SignIn } = shared;
  const { Dot, Build } = defineBuild(sdk, shared);

  const line = "1px solid var(--df-border)";
  const cut = { overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" };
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
        h("div", { style: { flex: 1, minWidth: 0 } }, selected === null || found === null ? null : h(Build, { key: `${chosen}#${selected}`, repository, id: selected, onChanged: list })),
      ),
    );
  };
}
