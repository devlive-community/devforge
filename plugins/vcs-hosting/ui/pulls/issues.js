// The Issues window: the issues of the project's repositories on GitHub, GitLab and Gitee, those
// assigned to the user when signed in. A list on the left, the chosen one on the right with its
// description and conversation; a branch to work on it is made from there, and the commit window
// then offers to name the issue in the commits.
//
// It asks the plugin's code (backend/src/lib.rs): `repositories`, `issues {root, remote, all,
// mine}`, `issue {root, remote, number}`, `issueComment {.., body}`, `startIssue {.., branch,
// latest}`, `links` and `signIn`.
import { defineShared } from "./shared.js";

export default function define(sdk) {
  const { React, ui } = sdk;
  const h = React.createElement;
  const { useCallback, useEffect, useMemo, useRef, useState } = React;
  const { More, withPage, failure, formatDate, keyOf, centered, muted, toolbar, prose, SignIn, Conversation } = defineShared(sdk);

  const STATE_TONE = { open: "success", progressing: "warning", closed: "neutral" };
  const line = "1px solid var(--df-border)";
  const cut = { overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" };

  /** Asks for the branch to work on `issue` and makes it. */
  function Start({ repository, issue, onDone, onCancel }) {
    const [branch, setBranch] = useState(issue.branch);
    const [latest, setLatest] = useState(false);
    const [busy, setBusy] = useState(false);
    const [error, setError] = useState(null);
    const create = async () => {
      if (busy || !branch.trim()) return;
      setBusy(true);
      setError(null);
      try {
        // Git sees the files on disk, and a checkout may replace them.
        await sdk.saveFiles();
        const answer = await sdk.backend.call("startIssue", { root: repository.root, remote: repository.remote, number: issue.number, branch, latest });
        onDone(answer.branch);
      } catch (e) {
        setError(failure(e));
        setBusy(false);
      }
    };
    return h(
      "div",
      { style: { ...toolbar, gap: 8, padding: "8px 12px" } },
      h(ui.Input, {
        size: "sm",
        value: branch,
        onValueChange: setBranch,
        "aria-label": sdk.t("issues.branch"),
        disabled: busy,
        style: { width: 280 },
        onKeyDown: (event) => {
          if (event.key === "Enter") void create();
        },
      }),
      h(ui.Checkbox, { checked: latest, onCheckedChange: setLatest, disabled: busy, label: sdk.t("issues.latest", { remote: repository.remote }) }),
      h(ui.Button, { size: "sm", variant: "primary", loading: busy, disabled: !branch.trim(), onClick: () => void create() }, sdk.t("issues.create")),
      h(ui.Button, { size: "sm", variant: "ghost", disabled: busy, onClick: onCancel }, sdk.t("pulls.cancel")),
      error ? h("span", { role: "alert", style: { color: "var(--df-danger)", fontSize: 12 } }, error) : null,
    );
  }

  function Detail({ repository, number }) {
    const [detail, setDetail] = useState(null);
    const [error, setError] = useState(null);
    const [tab, setTab] = useState("description");
    const [starting, setStarting] = useState(false);
    const [switching, setSwitching] = useState(false);

    useEffect(() => {
      let live = true;
      setDetail(null);
      setError(null);
      sdk.backend
        .call("issue", { root: repository.root, remote: repository.remote, number })
        .then((answer) => live && setDetail(answer))
        .catch((e) => live && setError(failure(e)));
      return () => {
        live = false;
      };
    }, [repository.root, repository.remote, repository.signedIn, number]);

    if (error) return h(ui.Empty, { title: error });
    if (!detail) return h("div", { style: centered }, h(ui.Spinner, null));
    const { issue, started } = detail;
    const comments = detail.comments || [];
    const done = (branch) => {
      setStarting(false);
      setDetail({ ...detail, started: branch });
      ui.toast({ tone: "success", title: sdk.t("issues.started", { branch, number }) });
    };
    const resume = async () => {
      setSwitching(true);
      try {
        // Git sees the files on disk, and a checkout may replace them.
        await sdk.saveFiles();
        const answer = await sdk.backend.call("startIssue", { root: repository.root, remote: repository.remote, number, branch: started });
        done(answer.branch);
      } catch (e) {
        ui.toast({ tone: "danger", title: failure(e) });
      }
      setSwitching(false);
    };
    const content =
      tab === "conversation"
        ? h(Conversation, { method: "issueComment", repository, number, comments, error: detail.commentsError, onAdded: (comment) => setDetail({ ...detail, comments: [...comments, comment] }) })
        : issue.body.trim()
          ? h("p", { style: { ...prose, padding: 12 } }, issue.body)
          : h(ui.Empty, { title: sdk.t("pulls.noDescription") });
    const facts = [sdk.t("issues.by", { author: issue.author, date: formatDate(issue.created) })];
    if (issue.assignees.length > 0) facts.push(sdk.t("issues.assignees", { names: issue.assignees.join(", ") }));
    return h(
      "div",
      { style: { display: "flex", flexDirection: "column", height: "100%", minWidth: 0 } },
      h(
        "div",
        { style: { padding: "8px 12px", borderBottom: line, flexShrink: 0 } },
        h(
          "div",
          { style: { display: "flex", alignItems: "center", gap: 8 } },
          h("strong", { style: { ...cut, flex: 1, minWidth: 0, fontSize: 14 }, title: issue.title }, issue.title, h("span", { style: { ...muted, fontSize: 14 } }, ` #${issue.number}`)),
          issue.labels.map((label) => h(ui.Badge, { key: label }, label)),
          h(ui.Badge, { tone: STATE_TONE[issue.state] || "neutral" }, sdk.t(`issues.state.${issue.state}`)),
        ),
        h("div", { style: { ...muted, marginTop: 4 } }, facts.join(" · ")),
        h(
          "div",
          { style: { display: "flex", alignItems: "center", gap: 6, marginTop: 8 } },
          started
            ? h(ui.Button, { size: "sm", loading: switching, onClick: () => void resume() }, sdk.t("issues.continue", { branch: started }))
            : h(ui.Button, { size: "sm", disabled: starting, onClick: () => setStarting(true) }, sdk.t("issues.start")),
          h(ui.Button, { size: "sm", variant: "ghost", disabled: !issue.url, onClick: () => void sdk.openUrl(issue.url) }, sdk.t("pulls.openInBrowser")),
        ),
      ),
      starting ? h(Start, { repository, issue, onDone: done, onCancel: () => setStarting(false) }) : null,
      h(ui.Tabs, {
        value: tab,
        onValueChange: setTab,
        "aria-label": sdk.t("issues.sections"),
        items: [
          { value: "description", label: sdk.t("pulls.description") },
          { value: "conversation", label: detail.comments ? sdk.t("pulls.conversation", { count: comments.length }) : sdk.t("pulls.conversationUnknown") },
        ],
      }),
      h("div", { style: { flex: 1, minHeight: 0, overflow: "auto" } }, content),
    );
  }

  return function IssuesWindow() {
    const [listed, setListed] = useState(null);
    const [error, setError] = useState(null);
    const [chosen, setChosen] = useState(null);
    const [mine, setMine] = useState(true);
    const [all, setAll] = useState(false);
    const [find, setFind] = useState("");
    const [issues, setIssues] = useState(null);
    const [issuesError, setIssuesError] = useState(null);
    // The page read last, and whether there are more.
    const [paged, setPaged] = useState({ page: 1, more: false });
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
    const onlyMine = Boolean(repository && repository.signedIn && mine);

    useEffect(() => {
      if (!repository) return undefined;
      let live = true;
      setIssues(null);
      setIssuesError(null);
      sdk.backend
        .call("issues", { root: repository.root, remote: repository.remote, all, mine: onlyMine })
        .then((answer) => {
          if (!live) return;
          setIssues(answer.issues);
          setPaged({ page: 1, more: answer.more });
          setSelected((n) => (answer.issues.some((i) => i.number === n) ? n : null));
        })
        .catch((e) => live && setIssuesError(failure(e)));
      return () => {
        live = false;
      };
    }, [repository, all, onlyMine]);

    // Another list may have been asked for while the page was on its way.
    const showing = useRef(null);
    showing.current = `${chosen}\n${all}\n${onlyMine}`;
    const readMore = async () => {
      const of = showing.current;
      const page = paged.page + 1;
      const answer = await sdk.backend.call("issues", { root: repository.root, remote: repository.remote, all, mine: onlyMine, page });
      if (showing.current !== of) return;
      setIssues((now) => withPage(now || [], answer.issues));
      setPaged({ page, more: answer.more });
    };

    if (error) return h(ui.Empty, { title: error });
    if (!listed) return h("div", { style: centered }, h(ui.Spinner, null));
    if (!repository) return h(ui.Empty, { title: sdk.t("pulls.noRepository.title"), description: sdk.t("pulls.noRepository.description") });

    const create = async () => {
      try {
        const links = await sdk.backend.call("links", { root: repository.root, remote: repository.remote });
        await sdk.openUrl(links.newIssue);
      } catch (e) {
        setNotice(failure(e));
      }
    };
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
      repository.signedIn ? h(ui.Checkbox, { checked: mine, onCheckedChange: setMine, label: sdk.t("issues.mine") }) : null,
      h(ui.Checkbox, { checked: all, onCheckedChange: setAll, label: sdk.t("issues.closedToo") }),
      h(ui.Input, { size: "sm", value: find, onValueChange: setFind, placeholder: sdk.t("issues.find"), "aria-label": sdk.t("issues.find"), style: { width: 180 } }),
      h(ui.Button, { size: "sm", variant: "ghost", onClick: load }, sdk.t("pulls.refresh")),
      h(ui.Button, { size: "sm", variant: "ghost", onClick: () => void create() }, sdk.t("issues.new")),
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

    const words = find.trim().toLowerCase();
    const shown = (issues || []).filter((issue) => !words || `#${issue.number} ${issue.title} ${issue.labels.join(" ")}`.toLowerCase().includes(words));
    let list;
    if (issuesError) list = h(ui.Empty, { title: issuesError });
    else if (issues === null) list = h("div", { style: centered }, h(ui.Spinner, null));
    else if (shown.length === 0) list = h(ui.Empty, { title: sdk.t(onlyMine && !words ? "issues.noneMine" : "issues.none") });
    else
      list = shown.map((issue) =>
        h(
          "div",
          {
            key: issue.number,
            role: "option",
            "aria-selected": selected === issue.number,
            onClick: () => setSelected(issue.number),
            style: { padding: "6px 10px", borderBottom: line, cursor: "default", background: selected === issue.number ? "var(--df-active)" : undefined },
          },
          h(
            "div",
            { style: { display: "flex", alignItems: "center", gap: 6 } },
            h("span", { style: { ...cut, flex: 1, minWidth: 0, fontSize: 13 } }, issue.title),
            issue.state !== "open" ? h(ui.Badge, { tone: STATE_TONE[issue.state] }, sdk.t(`issues.state.${issue.state}`)) : null,
          ),
          h("div", { style: { ...muted, ...cut, marginTop: 2 } }, [`#${issue.number}`, issue.author, ...issue.labels, formatDate(issue.updated)].filter(Boolean).join(" · ")),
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
        h("div", { role: "listbox", "aria-label": sdk.t("toolwindow.issues"), style: { width: "40%", minWidth: 220, overflow: "auto", borderRight: line } }, list, issues && !issuesError && paged.more ? h(More, { key: `${chosen}#${all}#${onlyMine}`, onMore: readMore }) : null),
        h("div", { style: { flex: 1, minWidth: 0 } }, selected === null ? h(ui.Empty, { title: sdk.t("issues.choose") }) : h(Detail, { key: `${chosen}#${selected}`, repository, number: selected })),
      ),
    );
  };
}
