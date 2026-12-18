// The Pull Requests window: the pull requests (merge requests on GitLab) of the project's
// repositories on GitHub, GitLab and Gitee. A list on the left, the chosen one on the right with
// its description, files and conversation; a comment is added from the window, and Check Out
// brings its commits in as a local branch. A UI module: the host passes its React and
// components; styling uses them and the design variables (`var(--df-…)`).
//
// It asks the plugin's code (backend/src/lib.rs): `repositories`, `pulls {root, remote, all}`,
// `pull {root, remote, number}`, `comment {.., body}`, `checkout {..}`, `links {root, remote,
// path?}`, `signIn {root, remote, token}` and `signOut {root, remote}`.

export default function define(sdk) {
  const { React, ui } = sdk;
  const h = React.createElement;
  const { useCallback, useEffect, useMemo, useState } = React;

  function failure(error) {
    const code = (error && error.code) || "unknown";
    const key = `error.${code}`;
    const text = sdk.t(key, (error && error.params) || {});
    return text === key ? sdk.t("error.unknown", { code }) : text;
  }

  const dateFormat = new Intl.DateTimeFormat(undefined, { dateStyle: "medium", timeStyle: "short" });
  const formatDate = (iso) => {
    const date = new Date(iso);
    return Number.isNaN(date.getTime()) ? "" : dateFormat.format(date);
  };
  const keyOf = (repository) => `${repository.root}\n${repository.remote}`;
  const STATE_TONE = { open: "success", merged: "primary", closed: "neutral" };
  const STATUS_TONE = { added: "success", deleted: "danger", renamed: "warning", modified: "neutral" };

  const centered = { display: "flex", alignItems: "center", justifyContent: "center", height: "100%" };
  const muted = { color: "var(--df-fg-muted)", fontSize: 12 };
  const toolbar = { display: "flex", alignItems: "center", gap: 6, padding: "4px 8px", borderBottom: "1px solid var(--df-border)", flexShrink: 0, flexWrap: "wrap" };
  const prose = { whiteSpace: "pre-wrap", wordBreak: "break-word", fontSize: 13, lineHeight: 1.5, margin: 0 };

  function SignIn({ repository, onDone, onCancel }) {
    const [token, setToken] = useState("");
    const [busy, setBusy] = useState(false);
    const [error, setError] = useState(null);
    const save = async () => {
      setBusy(true);
      setError(null);
      try {
        const answer = await sdk.backend.call("signIn", { root: repository.root, remote: repository.remote, token });
        onDone(answer.login);
      } catch (e) {
        setError(failure(e));
        setBusy(false);
      }
    };
    return h(
      "div",
      { style: { ...toolbar, gap: 8 } },
      h("span", { style: muted }, sdk.t("pulls.tokenHint", { host: repository.host })),
      h(ui.Input, {
        size: "sm",
        type: "password",
        value: token,
        onValueChange: setToken,
        placeholder: sdk.t("pulls.token"),
        "aria-label": sdk.t("pulls.token"),
        disabled: busy,
        style: { width: 240 },
        onKeyDown: (event) => {
          if (event.key === "Enter" && token.trim()) void save();
        },
      }),
      h(ui.Button, { size: "sm", variant: "primary", loading: busy, disabled: !token.trim(), onClick: save }, sdk.t("pulls.save")),
      h(ui.Button, { size: "sm", variant: "ghost", disabled: busy, onClick: () => void sdk.openUrl(repository.tokenPage) }, sdk.t("pulls.createToken")),
      h(ui.Button, { size: "sm", variant: "ghost", disabled: busy, onClick: onCancel }, sdk.t("pulls.cancel")),
      error ? h("span", { style: { color: "var(--df-danger)", fontSize: 12 } }, error) : null,
    );
  }

  function Files({ files, error }) {
    if (error) return h(ui.Empty, { title: failure(error) });
    if (!files.length) return h(ui.Empty, { title: sdk.t("pulls.noFiles") });
    return h(
      "div",
      null,
      files.map((file) =>
        h(
          "div",
          { key: file.path, style: { display: "flex", alignItems: "center", gap: 8, padding: "3px 12px", fontSize: 12 } },
          h(ui.Badge, { tone: STATUS_TONE[file.status] || "neutral" }, sdk.t(`pulls.file.${file.status}`)),
          h("span", { style: { flex: 1, minWidth: 0, overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" }, title: file.path }, file.path, file.previous ? h("span", { style: muted }, " ", sdk.t("pulls.renamedFrom", { path: file.previous })) : null),
          h("span", { style: { color: "var(--df-success)", fontVariantNumeric: "tabular-nums" } }, `+${file.additions}`),
          h("span", { style: { color: "var(--df-danger)", fontVariantNumeric: "tabular-nums" } }, `−${file.deletions}`),
        ),
      ),
    );
  }

  function Conversation({ repository, number, comments, error, onAdded }) {
    const [text, setText] = useState("");
    const [busy, setBusy] = useState(false);
    const [problem, setProblem] = useState(null);
    const post = async () => {
      setBusy(true);
      setProblem(null);
      try {
        const comment = await sdk.backend.call("comment", { root: repository.root, remote: repository.remote, number, body: text });
        setText("");
        onAdded(comment);
      } catch (e) {
        setProblem(failure(e));
      }
      setBusy(false);
    };
    const thread = error
      ? h(ui.Empty, { title: failure(error) })
      : !comments.length
        ? h(ui.Empty, { title: sdk.t("pulls.noComments") })
        : comments.map((comment, index) =>
            h(
              "div",
              { key: index, style: { padding: "8px 12px", borderBottom: "1px solid var(--df-border)" } },
              h("div", { style: { ...muted, marginBottom: 4 } }, h("strong", { style: { color: "var(--df-fg)" } }, comment.author), " · ", formatDate(comment.created)),
              h("p", { style: prose }, comment.body),
            ),
          );
    return h(
      "div",
      { style: { display: "flex", flexDirection: "column", gap: 8 } },
      h("div", null, thread),
      repository.signedIn
        ? h(
            "div",
            { style: { display: "flex", flexDirection: "column", gap: 6, padding: "0 12px 12px" } },
            h(ui.Textarea, {
              value: text,
              onValueChange: setText,
              rows: 3,
              placeholder: sdk.t("pulls.comment"),
              "aria-label": sdk.t("pulls.comment"),
              disabled: busy,
              onKeyDown: (event) => {
                if (event.key === "Enter" && (event.metaKey || event.ctrlKey) && text.trim()) {
                  event.preventDefault();
                  void post();
                }
              },
            }),
            h(
              "div",
              { style: { display: "flex", alignItems: "center", gap: 8 } },
              h(ui.Button, { size: "sm", variant: "primary", loading: busy, disabled: !text.trim(), onClick: post }, sdk.t("pulls.post")),
              problem ? h("span", { style: { color: "var(--df-danger)", fontSize: 12 } }, problem) : null,
            ),
          )
        : h("div", { style: { ...muted, padding: "0 12px 12px" } }, sdk.t("pulls.signInToComment")),
    );
  }

  function Detail({ repository, number }) {
    const [detail, setDetail] = useState(null);
    const [error, setError] = useState(null);
    const [tab, setTab] = useState("description");
    const [status, setStatus] = useState(null);
    const [checking, setChecking] = useState(false);

    useEffect(() => {
      let live = true;
      setDetail(null);
      setError(null);
      setStatus(null);
      sdk.backend
        .call("pull", { root: repository.root, remote: repository.remote, number })
        .then((answer) => live && setDetail(answer))
        .catch((e) => live && setError(failure(e)));
      return () => {
        live = false;
      };
    }, [repository.root, repository.remote, repository.signedIn, number]);

    if (error) return h(ui.Empty, { title: error });
    if (!detail) return h("div", { style: centered }, h(ui.Spinner, null));
    const pull = detail.pull;
    const checkout = async () => {
      setChecking(true);
      setStatus(null);
      try {
        const answer = await sdk.backend.call("checkout", { root: repository.root, remote: repository.remote, number });
        setStatus({ text: sdk.t("pulls.checkedOut", { branch: answer.branch }) });
      } catch (e) {
        setStatus({ text: failure(e), danger: true });
      }
      setChecking(false);
    };
    const comments = detail.comments || [];
    let content;
    if (tab === "files") content = h(Files, { files: detail.files || [], error: detail.filesError });
    else if (tab === "conversation")
      content = h(Conversation, {
        repository,
        number,
        comments,
        error: detail.commentsError,
        onAdded: (comment) => setDetail({ ...detail, comments: [...comments, comment] }),
      });
    else content = pull.body.trim() ? h("p", { style: { ...prose, padding: 12 } }, pull.body) : h(ui.Empty, { title: sdk.t("pulls.noDescription") });

    return h(
      "div",
      { style: { display: "flex", flexDirection: "column", height: "100%", minWidth: 0 } },
      h(
        "div",
        { style: { padding: "8px 12px", borderBottom: "1px solid var(--df-border)", flexShrink: 0 } },
        h(
          "div",
          { style: { display: "flex", alignItems: "center", gap: 8 } },
          h("strong", { style: { flex: 1, minWidth: 0, fontSize: 14, overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" }, title: pull.title }, pull.title, h("span", { style: { ...muted, fontSize: 14 } }, ` #${pull.number}`)),
          h(ui.Badge, { tone: STATE_TONE[pull.state] || "neutral" }, sdk.t(`pulls.state.${pull.state}`)),
          pull.draft ? h(ui.Badge, null, sdk.t("pulls.draft")) : null,
        ),
        h("div", { style: { ...muted, marginTop: 4 } }, sdk.t("pulls.by", { author: pull.author, source: pull.source, target: pull.target })),
        h(
          "div",
          { style: { display: "flex", alignItems: "center", gap: 6, marginTop: 8 } },
          h(ui.Button, { size: "sm", loading: checking, disabled: pull.state !== "open", onClick: checkout }, sdk.t("pulls.checkout")),
          h(ui.Button, { size: "sm", variant: "ghost", disabled: !pull.url, onClick: () => void sdk.openUrl(pull.url) }, sdk.t("pulls.openInBrowser")),
          status ? h("span", { style: { fontSize: 12, color: status.danger ? "var(--df-danger)" : "var(--df-fg-muted)" } }, status.text) : null,
        ),
      ),
      h(ui.Tabs, {
        value: tab,
        onValueChange: setTab,
        "aria-label": sdk.t("pulls.sections"),
        items: [
          { value: "description", label: sdk.t("pulls.description") },
          { value: "files", label: detail.files ? sdk.t("pulls.files", { count: detail.files.length }) : sdk.t("pulls.filesUnknown") },
          { value: "conversation", label: detail.comments ? sdk.t("pulls.conversation", { count: comments.length }) : sdk.t("pulls.conversationUnknown") },
        ],
      }),
      h("div", { style: { flex: 1, minHeight: 0, overflow: "auto" } }, content),
    );
  }

  return function PullRequestsWindow() {
    const [listed, setListed] = useState(null);
    const [error, setError] = useState(null);
    const [chosen, setChosen] = useState(null);
    const [all, setAll] = useState(false);
    const [pulls, setPulls] = useState(null);
    const [pullsError, setPullsError] = useState(null);
    const [selected, setSelected] = useState(null);
    const [signingIn, setSigningIn] = useState(false);
    const [notice, setNotice] = useState(null);
    const [reload, setReload] = useState(0);

    const loadRepositories = useCallback(() => {
      setError(null);
      sdk.backend
        .call("repositories")
        .then((answer) => {
          setListed(answer);
          setChosen((key) => (answer.repositories.some((r) => keyOf(r) === key) ? key : answer.repositories[0] ? keyOf(answer.repositories[0]) : null));
        })
        .catch((e) => setError(failure(e)));
    }, []);
    useEffect(loadRepositories, [loadRepositories]);

    const repository = useMemo(() => (listed ? listed.repositories.find((r) => keyOf(r) === chosen) || null : null), [listed, chosen]);

    useEffect(() => {
      if (!repository) return undefined;
      let live = true;
      setPulls(null);
      setPullsError(null);
      sdk.backend
        .call("pulls", { root: repository.root, remote: repository.remote, all })
        .then((answer) => {
          if (!live) return;
          setPulls(answer.pulls);
          setSelected((n) => (answer.pulls.some((p) => p.number === n) ? n : null));
        })
        .catch((e) => live && setPullsError(failure(e)));
      return () => {
        live = false;
      };
    }, [repository, all, reload]);

    const openOnWeb = async (which) => {
      try {
        const links = await sdk.backend.call("links", { root: repository.root, remote: repository.remote, path: sdk.activeFile() });
        const url = which === "newPull" ? links.newPull : links.file || links.project;
        if (url) await sdk.openUrl(url);
      } catch (e) {
        setNotice(failure(e));
      }
    };
    const signOut = async () => {
      try {
        await sdk.backend.call("signOut", { root: repository.root, remote: repository.remote });
        setNotice(null);
        loadRepositories();
      } catch (e) {
        setNotice(failure(e));
      }
    };

    if (error) return h(ui.Empty, { title: error });
    if (!listed) return h("div", { style: centered }, h(ui.Spinner, null));
    if (!repository) return h(ui.Empty, { title: sdk.t("pulls.noRepository.title"), description: sdk.t("pulls.noRepository.description") });

    const service = sdk.t(`service.${repository.service}`);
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
      h(ui.Checkbox, { checked: all, onCheckedChange: setAll, label: sdk.t("pulls.closedToo") }),
      h(ui.Button, { size: "sm", variant: "ghost", onClick: () => setReload((n) => n + 1) }, sdk.t("pulls.refresh")),
      h(ui.Button, { size: "sm", variant: "ghost", onClick: () => void openOnWeb("file") }, sdk.t("pulls.openOnWeb", { service })),
      repository.branch ? h(ui.Button, { size: "sm", variant: "ghost", onClick: () => void openOnWeb("newPull") }, sdk.t("pulls.newPull")) : null,
      h("span", { style: { flex: 1 } }),
      notice ? h("span", { style: muted }, notice) : null,
      repository.signedIn
        ? h(ui.Button, { size: "sm", variant: "ghost", onClick: signOut }, sdk.t("pulls.signOut", { host: repository.host }))
        : h(ui.Button, { size: "sm", disabled: signingIn, onClick: () => setSigningIn(true) }, sdk.t("pulls.signIn", { host: repository.host })),
    );
    const form = signingIn
      ? h(SignIn, {
          repository,
          onCancel: () => setSigningIn(false),
          onDone: (login) => {
            setSigningIn(false);
            setNotice(sdk.t("pulls.signedIn", { host: repository.host, login }));
            loadRepositories();
          },
        })
      : null;

    let list;
    if (pullsError) list = h(ui.Empty, { title: pullsError });
    else if (pulls === null) list = h("div", { style: centered }, h(ui.Spinner, null));
    else if (pulls.length === 0) list = h(ui.Empty, { title: sdk.t(all ? "pulls.noneAll" : "pulls.none") });
    else
      list = pulls.map((pull) =>
        h(
          "div",
          {
            key: pull.number,
            role: "option",
            "aria-selected": selected === pull.number,
            onClick: () => setSelected(pull.number),
            style: { padding: "6px 10px", borderBottom: "1px solid var(--df-border)", cursor: "default", background: selected === pull.number ? "var(--df-active)" : undefined },
          },
          h(
            "div",
            { style: { display: "flex", alignItems: "center", gap: 6 } },
            h("span", { style: { flex: 1, minWidth: 0, fontSize: 13, overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" } }, pull.title),
            pull.draft ? h(ui.Badge, null, sdk.t("pulls.draft")) : null,
            pull.state !== "open" ? h(ui.Badge, { tone: STATE_TONE[pull.state] }, sdk.t(`pulls.state.${pull.state}`)) : null,
          ),
          h("div", { style: { ...muted, marginTop: 2, overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" } }, `#${pull.number} · ${pull.author} · ${pull.source} → ${pull.target} · ${formatDate(pull.updated)}`),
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
        h("div", { role: "listbox", "aria-label": sdk.t("toolwindow.pulls"), style: { width: "40%", minWidth: 220, overflow: "auto", borderRight: "1px solid var(--df-border)" } }, list),
        h("div", { style: { flex: 1, minWidth: 0 } }, selected === null ? h(ui.Empty, { title: sdk.t("pulls.choose") }) : h(Detail, { key: `${chosen}#${selected}`, repository, number: selected })),
      ),
    );
  };
}
