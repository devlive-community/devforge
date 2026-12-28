// The Pull Requests window: the pull requests (merge requests on GitLab) of the project's
// repositories on GitHub, GitLab and Gitee. A list on the left, the chosen one on the right with
// its description, files and conversation; it is commented on, approved and merged from the
// window (see review.js), and Check Out brings its commits in as a local branch. A UI module: the host passes its React and
// components; styling uses them and the design variables (`var(--df-…)`).
//
// It asks the plugin's code (backend/src/lib.rs): `repositories`, `pulls {root, remote, all}`,
// `pull {root, remote, number, rows}`, `review {..}`, `comment {.., body}`, `checkout {..}`, `links {root, remote,
// path?}`, `checks {root, remote, revision?}`, `signIn {root, remote, token}` and `signOut {root, remote}`.

import { defineBuild } from "./build.js";
import { definePublish } from "./publish.js";
import { defineReview } from "./review.js";
import { defineShared } from "./shared.js";

export default function define(sdk) {
  const { React, ui } = sdk;
  const h = React.createElement;
  const { useCallback, useEffect, useMemo, useRef, useState } = React;

  const shared = defineShared(sdk);
  const { failure, formatDate, keyOf, centered, muted, toolbar, prose, SignIn, Conversation, More, withPage } = shared;
  const { Files, Verdict, Merge } = defineReview(sdk, shared);
  const { Publish } = definePublish(sdk, shared);
  const { Dot, Build } = defineBuild(sdk, shared);

  /** The builds of a pull request's last commit: one of them, chosen above when there are more. */
  function Checks({ repository, checks, error, onChanged }) {
    const [chosen, setChosen] = useState(null);
    if (error) return h(ui.Empty, { title: error });
    if (!checks) return h("div", { style: centered }, h(ui.Spinner, null));
    if (checks.builds.length === 0) return h(ui.Empty, { title: sdk.t("pulls.noChecks") });
    const build = checks.builds.find((b) => b.id === chosen) || checks.builds.find((b) => b.state === checks.state) || checks.builds[0];
    return h(
      "div",
      { style: { display: "flex", flexDirection: "column", height: "100%" } },
      checks.builds.length > 1
        ? h(
            "div",
            { role: "listbox", "aria-label": sdk.t("pulls.checksOf"), style: { display: "flex", flexWrap: "wrap", gap: 4, padding: "6px 8px", borderBottom: "1px solid var(--df-border)", flexShrink: 0 } },
            checks.builds.map((b) =>
              h("div", { key: b.id, role: "option", "aria-selected": b === build, onClick: () => setChosen(b.id), style: { display: "flex", alignItems: "center", gap: 6, padding: "3px 8px", borderRadius: 6, fontSize: 12, cursor: "default", background: b === build ? "var(--df-active)" : undefined } }, h(Dot, { state: b.state }), b.name || `#${b.number}`),
            ),
          )
        : null,
      h("div", { style: { flex: 1, minHeight: 0 } }, h(Build, { key: build.id, repository, id: build.id, onChanged })),
    );
  }
  /** How many pull requests a page lists (PULLS_A_PAGE in backend/src/api.rs). */
  const PAGE = 50;
  const STATE_TONE = { open: "success", merged: "primary", closed: "neutral" };

  function Detail({ repository, number, onChanged }) {
    const [detail, setDetail] = useState(null);
    const [error, setError] = useState(null);
    const [tab, setTab] = useState("description");
    const [status, setStatus] = useState(null);
    const [checking, setChecking] = useState(false);
    // The comments on lines and who approved: `null` until they are there.
    const [review, setReview] = useState(null);
    const [asking, setAsking] = useState(null);
    const [checks, setChecks] = useState(null);
    const [checksError, setChecksError] = useState(null);
    const [again, setAgain] = useState(0);

    useEffect(() => {
      let live = true;
      const target = { root: repository.root, remote: repository.remote, number };
      setError(null);
      sdk.backend
        .call("pull", { ...target, rows: true })
        .then((answer) => live && setDetail(answer))
        .catch((e) => live && setError(failure(e)));
      sdk.backend
        .call("review", target)
        .then((answer) => live && setReview(answer))
        .catch((e) => live && setReview({ threadsError: e }));
      return () => {
        live = false;
      };
    }, [repository.root, repository.remote, repository.signedIn, number, again]);

    const revision = detail && detail.pull.revision;
    const loadChecks = useCallback(() => {
      if (!revision) return undefined;
      let live = true;
      sdk.backend.call("checks", { root: repository.root, remote: repository.remote, revision }).then(
        (answer) => {
          if (!live) return;
          setChecks(answer.checks[revision] || { state: null, builds: [] });
          setChecksError(null);
        },
        (e) => live && setChecksError(failure(e)),
      );
      return () => {
        live = false;
      };
    }, [repository.root, repository.remote, repository.signedIn, revision]);
    useEffect(loadChecks, [loadChecks]);

    if (error) return h(ui.Empty, { title: error });
    if (!detail) return h("div", { style: centered }, h(ui.Spinner, null));
    const pull = detail.pull;
    const checkout = async () => {
      setChecking(true);
      setStatus(null);
      try {
        // Git sees the files on disk, and a checkout may replace them.
        await sdk.saveFiles();
        const answer = await sdk.backend.call("checkout", { root: repository.root, remote: repository.remote, number });
        setStatus({ text: sdk.t("pulls.checkedOut", { branch: answer.branch }) });
      } catch (e) {
        setStatus({ text: failure(e), danger: true });
      }
      setChecking(false);
    };
    const comments = detail.comments || [];
    let content;
    const setThreads = (change) => setReview((now) => ({ ...now, threads: change((now && now.threads) || []) }));
    const changes = () =>
      h(Files, {
        files: detail.files || [],
        error: detail.filesError,
        review,
        repository,
        number,
        refs: detail.refs,
        onThread: (thread) => (thread ? setThreads((all) => [...all, thread]) : setAgain((n) => n + 1)),
        onReply: (thread, comment) => setThreads((all) => all.map((t) => (t.id === thread.id ? { ...t, comments: [...t.comments, comment] } : t))),
      });
    if (tab === "files") content = changes();
    else if (tab === "checks") content = h(Checks, { repository, checks, error: checksError, onChanged: loadChecks });
    else if (tab === "conversation")
      content = h(Conversation, {
        method: "comment",
        repository,
        number,
        comments,
        error: detail.commentsError,
        onAdded: (comment) => setDetail({ ...detail, comments: [...comments, comment] }),
      });
    else content = pull.body.trim() ? h("p", { style: { ...prose, padding: 12 } }, pull.body) : h(ui.Empty, { title: sdk.t("pulls.noDescription") });

    const opinions = (review && review.opinions) || [];
    const done = (text) => {
      setStatus({ text });
      setAgain((n) => n + 1);
      onChanged();
    };
    const dialog = { repository, pull, refs: detail.refs, abilities: detail.abilities, opinions, onDone: done, onClose: () => setAsking(null) };
    const canReview = repository.signedIn && pull.state === "open";

    return h(
      "div",
      { style: { display: "flex", flexDirection: "column", height: "100%", minWidth: 0 } },
      asking === "changes"
        ? h(
            ui.Modal,
            { open: true, onOpenChange: (next) => !next && setAsking(null), title: `${pull.title} #${pull.number}`, closeLabel: sdk.t("pulls.close"), size: "xl" },
            h("div", { style: { height: "min(640px, calc(100vh - 160px))", overflow: "auto", border: "1px solid var(--df-border)", borderRadius: 6 } }, changes()),
          )
        : null,
      asking === "review" ? h(Verdict, dialog) : null,
      asking === "merge" ? h(Merge, dialog) : null,
      h(
        "div",
        { style: { padding: "8px 12px", borderBottom: "1px solid var(--df-border)", flexShrink: 0 } },
        h(
          "div",
          { style: { display: "flex", alignItems: "center", gap: 8 } },
          h("strong", { style: { flex: 1, minWidth: 0, fontSize: 14, overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" }, title: pull.title }, pull.title, h("span", { style: { ...muted, fontSize: 14 } }, ` #${pull.number}`)),
          h(ui.Badge, { tone: STATE_TONE[pull.state] || "neutral" }, sdk.t(`pulls.state.${pull.state}`)),
          pull.draft ? h(ui.Badge, null, sdk.t("pulls.draft")) : null,
          h(ui.Button, { size: "sm", loading: checking, disabled: pull.state !== "open", onClick: checkout }, sdk.t("pulls.checkout")),
          h(ui.Button, { size: "sm", onClick: () => setAsking("changes") }, sdk.t("pulls.viewChanges")),
          h(ui.Button, { size: "sm", disabled: !canReview, title: repository.signedIn ? undefined : sdk.t("pulls.signInToReview"), onClick: () => setAsking("review") }, sdk.t("pulls.review")),
          h(ui.Button, { size: "sm", disabled: !canReview || pull.draft, title: repository.signedIn ? undefined : sdk.t("pulls.signInToReview"), onClick: () => setAsking("merge") }, sdk.t("pulls.mergeOpen")),
          h(ui.Button, { size: "sm", variant: "ghost", disabled: !pull.url, onClick: () => void sdk.openUrl(pull.url) }, sdk.t("pulls.openInBrowser")),
        ),
        h("div", { style: { ...muted, marginTop: 4 } }, sdk.t("pulls.by", { author: pull.author, source: pull.source, target: pull.target }), opinions.map((opinion) => h("span", { key: opinion.author }, " · ", h("span", { style: { color: opinion.approved ? "var(--df-success)" : "var(--df-danger)" } }, sdk.t(opinion.approved ? "pulls.approvedBy" : "pulls.changesBy", { author: opinion.author })))), status ? h("span", { role: "status", style: { color: status.danger ? "var(--df-danger)" : "var(--df-fg)" } }, " · ", status.text) : null),
      ),
      h(ui.Tabs, {
        value: tab,
        onValueChange: setTab,
        "aria-label": sdk.t("pulls.sections"),
        items: [
          { value: "description", label: sdk.t("pulls.description") },
          { value: "files", label: detail.files ? sdk.t("pulls.files", { count: detail.files.length }) : sdk.t("pulls.filesUnknown") },
          { value: "conversation", label: detail.comments ? sdk.t("pulls.conversation", { count: comments.length }) : sdk.t("pulls.conversationUnknown") },
          ...(repository.service === "gitee" ? [] : [{ value: "checks", label: sdk.t("pulls.checks"), icon: checks && checks.state ? h(Dot, { state: checks.state }) : undefined }]),
        ],
      }),
      h("div", { style: { flex: 1, minHeight: 0, overflow: "auto" } }, content),
    );
  }

  function Pulls({ onPublish }) {
    const [listed, setListed] = useState(null);
    const [error, setError] = useState(null);
    const [chosen, setChosen] = useState(null);
    const [all, setAll] = useState(false);
    const [pulls, setPulls] = useState(null);
    const [pullsError, setPullsError] = useState(null);
    // The page read last, and whether there are more.
    const [paged, setPaged] = useState({ page: 1, more: false });
    const [selected, setSelected] = useState(null);
    const [signingIn, setSigningIn] = useState(false);
    const [notice, setNotice] = useState(null);
    const [reload, setReload] = useState(0);
    // How the newest builds went, by commit; what fails here is told in the pull request itself.
    const [checks, setChecks] = useState({});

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
          setPaged({ page: 1, more: answer.more });
          setSelected((n) => (answer.pulls.some((p) => p.number === n) ? n : null));
        })
        .catch((e) => live && setPullsError(failure(e)));
      return () => {
        live = false;
      };
    }, [repository, all, reload]);

    useEffect(() => {
      setChecks({});
      if (!repository || repository.service === "gitee") return undefined;
      let live = true;
      sdk.backend.call("checks", { root: repository.root, remote: repository.remote }).then(
        (answer) => live && setChecks(answer.checks),
        () => undefined,
      );
      return () => {
        live = false;
      };
    }, [repository, reload]);

    // After a merge or a review: the list as it is now, without a spinner in between.
    const refreshQuietly = () =>
      sdk.backend.call("pulls", { root: repository.root, remote: repository.remote, all }).then(
        (answer) => setPulls((now) => {
          // The one looked at stays until the user goes on, also when it is no longer open.
          const kept = (now || []).find((p) => p.number === selected);
          const fresh = !kept || answer.pulls.some((p) => p.number === selected) ? answer.pulls : [{ ...kept, state: "merged" }, ...answer.pulls];
          // The pages read after the first stay as they were.
          return withPage(fresh, (now || []).slice(PAGE));
        }),
        () => undefined,
      );

    // Another list may have been asked for while the page was on its way.
    const showing = useRef(null);
    showing.current = `${chosen}\n${all}\n${reload}`;
    const readMore = async () => {
      const of = showing.current;
      const page = paged.page + 1;
      const answer = await sdk.backend.call("pulls", { root: repository.root, remote: repository.remote, all, page });
      if (showing.current !== of) return;
      setPulls((now) => withPage(now || [], answer.pulls));
      setPaged({ page, more: answer.more });
    };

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
    if (!repository) return h(ui.Empty, { title: sdk.t("pulls.noRepository.title"), description: sdk.t("pulls.noRepository.description"), action: h(ui.Button, { size: "sm", variant: "primary", onClick: onPublish }, sdk.t("publish.open")) });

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
            checks[pull.revision] ? h(Dot, { state: checks[pull.revision].state }) : null,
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
        h("div", { role: "listbox", "aria-label": sdk.t("toolwindow.pulls"), style: { width: "40%", minWidth: 220, overflow: "auto", borderRight: "1px solid var(--df-border)" } }, list, pulls && !pullsError && paged.more ? h(More, { key: showing.current, onMore: readMore }) : null),
        h("div", { style: { flex: 1, minWidth: 0 } }, selected === null ? h(ui.Empty, { title: sdk.t("pulls.choose") }) : h(Detail, { key: `${chosen}#${selected}`, repository, number: selected, onChanged: refreshQuietly })),
      ),
    );
  }

  return function PullRequestsWindow() {
    const [publishing, setPublishing] = useState(null);
    // A project published here is listed at once.
    const [published, setPublished] = useState(0);
    const publish = useCallback(async () => {
      try {
        const known = await sdk.backend.call("publishable");
        if (known.folders.length === 0) ui.toast({ title: sdk.t("publish.already") });
        else if (known.accounts.length === 0) ui.toast({ title: sdk.t("publish.signIn"), tone: "warning" });
        else setPublishing(known);
      } catch (e) {
        ui.toast({ title: failure(e), tone: "danger" });
      }
    }, []);
    useEffect(() => sdk.onCommand("org.devlive.devforge.vcs-hosting.pulls.publish", () => void publish()), [publish]);
    return h(
      React.Fragment,
      null,
      h(Pulls, { key: published, onPublish: () => void publish() }),
      publishing ? h(Publish, { known: publishing, onClose: () => setPublishing(null), onPublished: () => setPublished((n) => n + 1) }) : null,
    );
  };
}
