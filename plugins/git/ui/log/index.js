// The Git log window: a repository's commits newest first with the graph of their branches and
// merges beside them, and the selected commit's message and files; a double click on a file
// compares it before and after the commit. A UI module: the host passes its React and
// components; styling uses them and the design variables (`var(--df-…)`).
//
// Show History (the command `org.devlive.devforge.git.log.showHistory`, from the editor's and
// the project view's menus) narrows it to the commits that changed one file or folder.
//
// The search field and the author field narrow it too. A commit's menu applies it, undoes it,
// moves the branch to it, or starts a branch from it. In place of commits it lists the changes
// put aside (stashes), whose menu brings them back.
//
// It asks the plugin's code: `heads`, `log {root, limit, all, path?, filter}`,
// `details {root, commit}`, `compareAt {root, commit, path, orig}` (backend/src/history.rs);
// `cherryPick`, `revert`, `checkoutCommit {root, commit}`, `reset {root, commit, mode}`,
// `leaving {root, commit}`
// (commits.rs), `newBranch`; `stashes {root}`, `stashDetails {root, commit}`,
// `stashAct {root, commit, action}` (stash.rs); and looks again on `changed` (a commit, a
// checkout).

export default function define(sdk) {
  const { React, ui } = sdk;
  const h = React.createElement;
  const { useCallback, useEffect, useMemo, useRef, useState } = React;

  const ROW = 24;
  const LANE = 12;
  const PAGE = 500;
  const MAX_LANES = 24;
  const COLORS = [
    "var(--df-ansi-blue)",
    "var(--df-ansi-green)",
    "var(--df-ansi-magenta)",
    "var(--df-ansi-yellow)",
    "var(--df-ansi-cyan)",
    "var(--df-ansi-red)",
    "var(--df-ansi-bright-blue)",
    "var(--df-ansi-bright-magenta)",
  ];
  const color = (index) => COLORS[index % COLORS.length];

  function failure(error) {
    const code = (error && error.code) || "unknown";
    const key = `error.${code}`;
    const text = sdk.t(key, (error && error.params) || {});
    return text === key ? sdk.t("error.unknown", { code }) : text;
  }

  const dateFormat = new Intl.DateTimeFormat(undefined, { dateStyle: "medium", timeStyle: "short" });
  const formatTime = (seconds) => dateFormat.format(new Date(seconds * 1000));

  const x = (lane) => 6 + Math.min(lane, MAX_LANES) * LANE;
  const y = (level) => (level * ROW) / 2;

  /** The graph beside one commit. */
  function Graph({ row, width }) {
    const parts = row.segments.map((segment, i) => {
      const [x1, y1, x2, y2] = [x(segment.from[0]), y(segment.from[1]), x(segment.to[0]), y(segment.to[1])];
      const d = x1 === x2 ? `M${x1} ${y1}L${x2} ${y2}` : `M${x1} ${y1}C${x1} ${(y1 + y2) / 2} ${x2} ${(y1 + y2) / 2} ${x2} ${y2}`;
      return h("path", { key: i, d, fill: "none", stroke: color(segment.color), strokeWidth: 1.6 });
    });
    parts.push(h("circle", { key: "dot", cx: x(row.lane), cy: y(1), r: 3.5, fill: color(row.color), stroke: "var(--df-surface)", strokeWidth: 1 }));
    return h("svg", { width, height: ROW, "aria-hidden": true, style: { flexShrink: 0, overflow: "hidden" } }, parts);
  }

  /** A branch or tag name beside a commit. */
  function Ref({ name }) {
    const head = name.startsWith("HEAD -> ");
    const tag = name.startsWith("tag: ");
    const text = head ? name.slice(8) : tag ? name.slice(5) : name;
    return h(
      "span",
      {
        style: {
          flexShrink: 0,
          fontSize: 11,
          lineHeight: "16px",
          padding: "0 5px",
          borderRadius: 4,
          border: "1px solid var(--df-border)",
          color: tag ? "var(--df-warning)" : head ? "var(--df-success)" : "var(--df-info)",
          fontWeight: head ? 600 : 400,
          whiteSpace: "nowrap",
        },
      },
      text,
    );
  }

  /** Asks for the new branch's name; `at` is the commit it starts from, null when closed. */
  function NewBranch({ at, busy, onClose, onCreate }) {
    const [name, setName] = useState("");
    const [switchTo, setSwitchTo] = useState(true);
    useEffect(() => setName(""), [at]);
    const create = () => !busy && name.trim() !== "" && onCreate(name.trim(), switchTo);
    return h(
      ui.Modal,
      {
        open: at !== null,
        onOpenChange: (open) => !busy && !open && onClose(),
        title: sdk.t("branch.newTitle", { base: at ? at.hash.slice(0, 8) : "" }),
        closeLabel: sdk.t("commit.close"),
        size: "sm",
        busy,
        footer: h(
          React.Fragment,
          null,
          h(ui.Button, { disabled: busy, onClick: onClose }, sdk.t("commit.cancel")),
          h(ui.Button, { variant: "primary", loading: busy, disabled: name.trim() === "", onClick: create }, sdk.t("branch.create")),
        ),
      },
      h(
        "div",
        { style: { display: "flex", flexDirection: "column", gap: 10 } },
        h(ui.Input, {
          value: name,
          onValueChange: setName,
          placeholder: sdk.t("branch.name"),
          "aria-label": sdk.t("branch.name"),
          autoFocus: true,
          onKeyDown: (event) => {
            if (event.key !== "Enter" || event.nativeEvent.isComposing) return;
            event.preventDefault();
            create();
          },
        }),
        h(ui.Checkbox, { checked: switchTo, onCheckedChange: setSwitchTo, label: sdk.t("branch.switch") }),
      ),
    );
  }

  /** Asks how to move the branch `name` to the commit `at`, null when closed. */
  function ResetDialog({ at, name, busy, onClose, onReset }) {
    const [mode, setMode] = useState("mixed");
    useEffect(() => setMode("mixed"), [at]);
    return h(
      ui.Modal,
      {
        open: at !== null,
        onOpenChange: (open) => !busy && !open && onClose(),
        title: sdk.t("reset.title", { name, commit: at ? at.hash.slice(0, 8) : "" }),
        description: at ? at.subject : "",
        closeLabel: sdk.t("commit.close"),
        size: "sm",
        busy,
        footer: h(
          React.Fragment,
          null,
          h(ui.Button, { disabled: busy, onClick: onClose }, sdk.t("commit.cancel")),
          h(ui.Button, { variant: mode === "hard" ? "danger" : "primary", loading: busy, onClick: () => onReset(mode) }, sdk.t("reset.confirm")),
        ),
      },
      h(
        "div",
        { style: { display: "flex", flexDirection: "column", gap: 8 } },
        h(ui.Select, {
          value: mode,
          onValueChange: setMode,
          options: ["soft", "mixed", "hard"].map((value) => ({ value, label: sdk.t(`reset.${value}`) })),
          "aria-label": sdk.t("reset.mode"),
        }),
        // As high for each, so that the dialog keeps its height.
        h(
          "div",
          { style: { fontSize: 12, color: "var(--df-fg-muted)" } },
          sdk.t("reset.leaving", { count: at ? at.leaving : 0 }),
        ),
        at && at.pushed > 0 ? h(ui.Banner, { tone: "warning" }, sdk.t("reset.pushed", { count: at.pushed })) : null,
        h("div", { style: { minHeight: 54, fontSize: 12, lineHeight: "18px", color: mode === "hard" ? "var(--df-danger)" : "var(--df-fg-muted)" } }, sdk.t(`reset.${mode}.hint`)),
      ),
    );
  }

  /** A commit's message and files, or with `stash` those of changes put aside. */
  function Details({ root, commit, stash }) {
    const [details, setDetails] = useState(null);
    const [error, setError] = useState(null);
    const [active, setActive] = useState(null);

    useEffect(() => {
      let live = true;
      setDetails(null);
      setError(null);
      sdk.backend.call(stash ? "stashDetails" : "details", { root, commit }).then(
        (answer) => live && setDetails(answer),
        (failed) => live && setError(failure(failed)),
      );
      return () => {
        live = false;
      };
    }, [root, commit, stash]);

    const compare = (file) => {
      sdk.backend.call("compareAt", { root, commit: file.at || commit, path: file.path, orig: file.orig }).then(
        (answer) => {
          const short = commit.slice(0, 8);
          sdk.showDiff({
            title: file.path,
            left: { title: sdk.t("log.diff.before", { commit: short }), text: answer.before },
            right: { title: sdk.t("log.diff.after", { commit: short }), text: answer.after },
          });
        },
        (failed) => setError(failure(failed)),
      );
    };

    if (error) return h("div", { style: { padding: 12 } }, h(ui.Banner, { tone: "danger" }, error));
    if (!details) return h("div", { style: { display: "flex", justifyContent: "center", padding: 16 } }, h(ui.Spinner, null));
    const muted = { fontSize: 12, color: "var(--df-fg-muted)" };
    return h(
      "div",
      { style: { display: "flex", flexDirection: "column", minHeight: 0, height: "100%" } },
      h(
        "div",
        { style: { padding: "8px 12px", borderBottom: "1px solid var(--df-border)", flexShrink: 0, maxHeight: "45%", overflow: "auto" } },
        h("div", { style: { whiteSpace: "pre-wrap", fontSize: 13, color: "var(--df-fg)", marginBottom: 6, userSelect: "text" } }, stash ? details.message || sdk.t("stash.unnamed") : details.message),
        h(
          "div",
          { style: { display: "flex", alignItems: "center", gap: 6, ...muted } },
          h("span", { style: { fontFamily: "var(--font-mono)", userSelect: "text" } }, details.hash.slice(0, 10)),
          h(ui.Button, { size: "sm", variant: "ghost", onClick: () => navigator.clipboard && navigator.clipboard.writeText(details.hash) }, sdk.t("log.copy")),
        ),
        h("div", { style: muted }, sdk.t("log.author", { author: `${details.author} <${details.email}>`, date: formatTime(details.time) })),
        details.committer !== details.author || details.committerTime !== details.time
          ? h("div", { style: muted }, sdk.t("log.committer", { committer: details.committer, date: formatTime(details.committerTime) }))
          : null,
        !stash && details.parents.length > 1 ? h("div", { style: muted }, sdk.t("log.parents", { parents: details.parents.map((p) => p.slice(0, 8)).join(", ") })) : null,
      ),
      h("div", { style: { padding: "6px 12px 2px", ...muted, flexShrink: 0 } }, sdk.t("log.files", { count: details.files.length })),
      h(
        "div",
        { role: "listbox", "aria-label": sdk.t("log.files", { count: details.files.length }), style: { flex: 1, minHeight: 0, overflow: "auto", paddingBottom: 4 } },
        details.files.map((file) => {
          const at = file.path.lastIndexOf("/");
          const status = sdk.t(`log.status.${file.status}`, { orig: file.orig || "" });
          return h(
            "div",
            {
              key: file.path,
              role: "option",
              "aria-selected": active === file.path,
              title: `${file.path} — ${status}`,
              onMouseDown: () => setActive(file.path),
              onDoubleClick: () => compare(file),
              onKeyDown: (event) => event.key === "Enter" && compare(file),
              tabIndex: 0,
              style: {
                display: "flex",
                alignItems: "center",
                gap: 6,
                height: ROW,
                padding: "0 12px",
                fontSize: 13,
                cursor: "default",
                whiteSpace: "nowrap",
                outline: "none",
                background: active === file.path ? "var(--df-active)" : "transparent",
              },
            },
            h(
              "span",
              {
                style: {
                  color: file.status === "A" ? "var(--df-success)" : file.status === "D" ? "var(--df-fg-subtle)" : "var(--df-info)",
                  textDecoration: file.status === "D" ? "line-through" : "none",
                  overflow: "hidden",
                  textOverflow: "ellipsis",
                },
              },
              at < 0 ? file.path : file.path.slice(at + 1),
            ),
            at > 0 ? h("span", { style: { fontSize: 12, color: "var(--df-fg-subtle)", overflow: "hidden", textOverflow: "ellipsis" } }, file.path.slice(0, at)) : null,
          );
        }),
      ),
    );
  }

  return function LogWindow() {
    const [heads, setHeads] = useState(null);
    const [index, setIndex] = useState(0);
    const [scope, setScope] = useState("all");
    // The file or folder whose history is shown, or null for all of it.
    const [file, setFile] = useState(null);
    const [limit, setLimit] = useState(PAGE);
    const [log, setLog] = useState(null);
    const [error, setError] = useState(null);
    const [selected, setSelected] = useState(null);
    // What the fields say, and what the log is narrowed to once typing stops.
    const [typed, setTyped] = useState({ text: "", author: "" });
    const [filter, setFilter] = useState({ text: "", author: "" });
    // The open menu: the commit (or stash) it is for and where.
    const [menu, setMenu] = useState(null);
    const [busy, setBusy] = useState(false);
    const [resetting, setResetting] = useState(null);
    const [branching, setBranching] = useState(null);
    const [dropping, setDropping] = useState(null);
    const listRef = useRef(null);
    // Counts what was asked for, so that a late answer does not replace a newer one.
    const asked = useRef(0);
    const stashes = scope === "stashes";
    const filtered = filter.text.trim() !== "" || filter.author.trim() !== "";

    useEffect(() => {
      if (typed.text === filter.text && typed.author === filter.author) return;
      const later = setTimeout(() => {
        setFilter(typed);
        setLimit(PAGE);
      }, 250);
      return () => clearTimeout(later);
    }, [typed, filter]);

    const repository = heads && heads.length > 0 ? heads[Math.min(index, heads.length - 1)] : null;
    const root = repository ? repository.root : null;

    const loadHeads = useCallback(() => {
      sdk.backend.call("heads").then(
        (next) => setHeads(next.repositories),
        (failed) => setError(failure(failed)),
      );
    }, []);

    const loadLog = useCallback(() => {
      if (!root) return;
      const mine = ++asked.current;
      const answer = stashes
        ? sdk.backend.call("stashes", { root }).then((found) => ({
            more: false,
            commits: found.stashes.map(({ hash, time, branch, message }) => ({
              commit: { hash, time, author: branch || "", subject: message || sdk.t("stash.unnamed"), refs: [], parents: [] },
            })),
          }))
        : sdk.backend.call("log", { root, limit, all: scope === "all", path: file, filter });
      answer.then(
        (next) => {
          if (mine !== asked.current) return;
          setLog({ ...next, stashes });
          setError(null);
        },
        (failed) => mine === asked.current && setError(failure(failed)),
      );
    }, [root, limit, scope, stashes, file, filter]);

    const showScope = useCallback((next) => {
      setScope(next);
      setLog(null);
      setSelected(null);
      setMenu(null);
      setLimit(PAGE);
    }, []);

    useEffect(() => sdk.onCommand("org.devlive.devforge.git.log.showStashes", () => showScope("stashes")), [showScope]);

    // Show History: the repository holding the file, narrowed to it.
    useEffect(
      () =>
        sdk.onCommand("org.devlive.devforge.git.log.showHistory", (args) => {
          const path = (args && (args.path || (args.item && args.item.path))) || sdk.activeFile();
          if (path) {
            setFile(path);
            // Of the commits; the fields may hide some of them.
            setScope((current) => (current === "stashes" ? "all" : current));
            setTyped({ text: "", author: "" });
            setSelected(null);
            setLimit(PAGE);
          }
        }),
      [],
    );
    useEffect(() => {
      if (!file || !heads) return;
      const norm = (path) => path.replace(/\\/g, "/").replace(/\/$/, "");
      const inside = (head) => norm(file) === norm(head.root) || norm(file).startsWith(norm(head.root) + "/");
      // The deepest repository holding it.
      let best = -1;
      heads.forEach((head, i) => {
        if (inside(head) && (best < 0 || head.root.length > heads[best].root.length)) best = i;
      });
      if (best >= 0) setIndex(best);
    }, [file, heads]);

    useEffect(() => {
      loadHeads();
      return sdk.backend.on("changed", () => {
        loadHeads();
        loadLog();
      });
    }, [loadHeads, loadLog]);

    useEffect(() => {
      loadLog();
    }, [loadLog]);

    const commits = log ? log.commits : [];
    const width = useMemo(() => {
      const lanes = commits.reduce((most, entry) => Math.max(most, entry.graph ? entry.graph.width : 0), 1);
      return x(Math.min(lanes, MAX_LANES + 1) - 1) + 8;
    }, [commits]);
    const selectedIndex = commits.findIndex((entry) => entry.commit.hash === selected);

    useEffect(() => {
      if (selectedIndex < 0 || !listRef.current) return;
      const top = selectedIndex * ROW;
      const box = listRef.current;
      if (top < box.scrollTop) box.scrollTop = top;
      else if (top + ROW > box.scrollTop + box.clientHeight) box.scrollTop = top + ROW - box.clientHeight;
    }, [selectedIndex]);

    /** Has the plugin's code do something to the repository, then says `done`. */
    const act = async (method, params, done) => {
      setBusy(true);
      try {
        // Git sees the files on disk, and may replace them.
        await sdk.saveFiles();
        const answer = await sdk.backend.call(method, { root, ...params });
        if (answer && answer.conflicts) ui.toast({ tone: "warning", title: sdk.t("log.conflicts") });
        else ui.toast({ tone: "success", title: done });
        setError(null);
        return true;
      } catch (failed) {
        setError(failure(failed));
        return false;
      } finally {
        setBusy(false);
      }
    };

    const closeMenu = useCallback(() => setMenu(null), []);
    const branchName = (repository && repository.branch && repository.branch.name) || "HEAD";

    /** Opens the reset dialog once it is known what leaves the branch, so that it opens whole. */
    const askReset = async (commit) => {
      try {
        const found = await sdk.backend.call("leaving", { root, commit: commit.hash });
        setResetting({ ...commit, ...found });
      } catch (failed) {
        setError(failure(failed));
      }
    };

    const entries = (commit) => {
      const short = commit.hash.slice(0, 8);
      const entry = (id, onSelect, disabled) => ({ kind: "item", id, label: sdk.t(`log.menu.${id}`, { name: branchName }), disabled: Boolean(disabled) || busy, onSelect });
      if (stashes) {
        const bring = (action) => () => void act("stashAct", { commit: commit.hash, action }, sdk.t("stash.applied"));
        return [entry("stashApply", bring("apply")), entry("stashPop", bring("pop")), { kind: "separator" }, entry("stashDrop", () => setDropping(commit))];
      }
      // A merge has no single change to apply or undo.
      const merge = commit.parents.length > 1;
      return [
        entry("copy", () => navigator.clipboard && navigator.clipboard.writeText(commit.hash)),
        { kind: "separator" },
        entry("cherryPick", () => void act("cherryPick", { commit: commit.hash }, sdk.t("log.picked", { commit: short })), merge),
        entry("revert", () => void act("revert", { commit: commit.hash }, sdk.t("log.reverted", { commit: short })), merge),
        { kind: "separator" },
        entry("reset", () => void askReset(commit)),
        entry("checkout", () => void act("checkoutCommit", { commit: commit.hash }, sdk.t("branch.checkedOut", { name: short }))),
        entry("branch", () => setBranching(commit)),
      ];
    };

    const onKeyDown = (event) => {
      if (commits.length === 0) return;
      if (event.key === "ContextMenu" || (event.key === "F10" && event.shiftKey)) {
        const row = selectedIndex >= 0 && document.getElementById(`git-log-${selected}`);
        if (!row) return;
        event.preventDefault();
        const at = row.getBoundingClientRect();
        setMenu({ commit: commits[selectedIndex].commit, at: { x: at.left + width, y: at.bottom }, keyboard: true });
        return;
      }
      const move = (to) => {
        event.preventDefault();
        setSelected(commits[Math.max(0, Math.min(commits.length - 1, to))].commit.hash);
      };
      if (event.key === "ArrowDown") move(selectedIndex < 0 ? 0 : selectedIndex + 1);
      else if (event.key === "ArrowUp") move(selectedIndex - 1);
      else if (event.key === "Home") move(0);
      else if (event.key === "End") move(commits.length - 1);
    };

    const toolbar = h(
      "div",
      { style: { display: "flex", alignItems: "center", flexWrap: "wrap", gap: 6, padding: "4px 8px", borderBottom: "1px solid var(--df-border)", flexShrink: 0 } },
      heads && heads.length > 1
        ? h("div", { style: { width: 150 } }, h(ui.Select, {
            size: "sm",
            value: String(Math.min(index, heads.length - 1)),
            onValueChange: (value) => {
              setIndex(Number(value));
              setSelected(null);
              setLimit(PAGE);
            },
            options: heads.map((head, i) => ({ value: String(i), label: head.name })),
            "aria-label": sdk.t("toolwindow.log"),
          }))
        : null,
      h("div", { style: { width: 150 } }, h(ui.Select, {
        size: "sm",
        value: scope,
        onValueChange: showScope,
        options: [
          { value: "all", label: sdk.t("log.all") },
          { value: "head", label: sdk.t("log.head") },
          { value: "stashes", label: sdk.t("log.stashes") },
        ],
        "aria-label": sdk.t("log.scope"),
      })),
      stashes
        ? null
        : [
            ["text", 200],
            ["author", 130],
          ].map(([field, wide]) =>
            h(
              "div",
              { key: field, style: { width: wide } },
              h(ui.Input, {
                size: "sm",
                type: "search",
                value: typed[field],
                onValueChange: (value) => setTyped((current) => ({ ...current, [field]: value })),
                placeholder: sdk.t(`log.find.${field}`),
                "aria-label": sdk.t(`log.find.${field}`),
              }),
            ),
          ),
      h(ui.Button, { size: "sm", variant: "ghost", disabled: !root, onClick: loadLog }, sdk.t("log.refresh")),
      file && !stashes
        ? h(
            "div",
            { style: { display: "flex", alignItems: "center", gap: 4, minWidth: 0, marginLeft: "auto" } },
            h(
              "span",
              { title: file, style: { fontSize: 12, color: "var(--df-fg-muted)", overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" } },
              sdk.t("log.historyOf", { name: file.split(/[\\/]/).pop() }),
            ),
            h(
              ui.Button,
              {
                size: "sm",
                variant: "ghost",
                onClick: () => {
                  setFile(null);
                  setSelected(null);
                  setLimit(PAGE);
                },
              },
              sdk.t("log.allFiles"),
            ),
          )
        : null,
    );

    let list;
    if (heads && heads.length === 0) {
      list = h(ui.Empty, { title: sdk.t("commit.empty.title"), description: sdk.t("commit.empty.description") });
    } else if (error && !log) {
      list = h(ui.Empty, { title: sdk.t("commit.failed"), description: error, action: h(ui.Button, { size: "sm", onClick: loadLog }, sdk.t("commit.retry")) });
    } else if (!log) {
      list = h("div", { style: { display: "flex", flex: 1, alignItems: "center", justifyContent: "center" } }, h(ui.Spinner, null));
    } else if (commits.length === 0) {
      list = h("div", { style: { padding: 12, fontSize: 13, color: "var(--df-fg-subtle)" } }, sdk.t(stashes ? "stash.empty" : filtered ? "log.noMatch" : "log.empty"));
    } else {
      list = h(
        "div",
        {
          ref: listRef,
          role: "listbox",
          tabIndex: 0,
          "aria-label": sdk.t("toolwindow.log"),
          "aria-activedescendant": selectedIndex >= 0 ? `git-log-${selected}` : undefined,
          onKeyDown,
          style: { flex: 1, minHeight: 0, overflow: "auto", outline: "none" },
        },
        commits.map(({ commit, graph }) =>
          h(
            "div",
            {
              key: commit.hash,
              id: `git-log-${commit.hash}`,
              role: "option",
              "aria-selected": commit.hash === selected,
              onMouseDown: () => setSelected(commit.hash),
              onContextMenu: (event) => {
                event.preventDefault();
                setSelected(commit.hash);
                setMenu({ commit, at: { x: event.clientX, y: event.clientY } });
              },
              style: {
                display: "flex",
                alignItems: "center",
                gap: 6,
                height: ROW,
                paddingRight: 8,
                fontSize: 13,
                cursor: "default",
                whiteSpace: "nowrap",
                background: commit.hash === selected ? "var(--df-active)" : "transparent",
              },
            },
            graph ? h(Graph, { row: graph, width }) : h("span", { style: { width: 2, flexShrink: 0 } }),
            ...commit.refs.filter((name) => name !== "HEAD").map((name) => h(Ref, { key: name, name })),
            h("span", { style: { flex: 1, minWidth: 0, overflow: "hidden", textOverflow: "ellipsis", color: "var(--df-fg)" } }, commit.subject),
            h("span", { style: { fontSize: 12, color: "var(--df-fg-muted)", maxWidth: 160, overflow: "hidden", textOverflow: "ellipsis" } }, commit.author),
            h("span", { style: { fontSize: 12, color: "var(--df-fg-subtle)", width: 130, textAlign: "right", flexShrink: 0 } }, formatTime(commit.time)),
          ),
        ),
        log.more
          ? h("div", { style: { padding: 6, display: "flex", justifyContent: "center" } }, h(ui.Button, { size: "sm", variant: "ghost", onClick: () => setLimit((n) => n + PAGE) }, sdk.t("log.more")))
          : null,
      );
    }

    return h(
      "div",
      { style: { display: "flex", flexDirection: "column", flex: 1, minHeight: 0, height: "100%" } },
      toolbar,
      error && log ? h(ui.Banner, { tone: "danger", closeLabel: sdk.t("commit.close"), onClose: () => setError(null) }, error) : null,
      h(
        "div",
        { style: { display: "flex", flex: 1, minHeight: 0 } },
        h("div", { style: { display: "flex", flexDirection: "column", flex: 3, minWidth: 0 } }, list),
        h(
          "div",
          { style: { flex: 2, minWidth: 0, borderLeft: "1px solid var(--df-border)", display: "flex", flexDirection: "column" } },
          selected && root && (!stashes || selectedIndex >= 0)
            ? h(Details, { key: selected, root, commit: selected, stash: stashes })
            : h("div", { style: { padding: 12, fontSize: 13, color: "var(--df-fg-subtle)" } }, sdk.t(stashes ? "stash.pick" : "log.pick")),
        ),
      ),
      menu ? h(ui.ContextMenu, { entries: entries(menu.commit), at: menu.at, keyboard: menu.keyboard, onClose: closeMenu }) : null,
      h(ResetDialog, {
        at: resetting,
        name: branchName,
        busy,
        onClose: () => setResetting(null),
        onReset: async (mode) => {
          await act("reset", { commit: resetting.hash, mode }, sdk.t("reset.done", { name: branchName, commit: resetting.hash.slice(0, 8) }));
          setResetting(null);
        },
      }),
      h(NewBranch, {
        at: branching,
        busy,
        onClose: () => setBranching(null),
        onCreate: async (name, switchTo) => {
          await act("newBranch", { name, start: branching.hash, switch: switchTo }, sdk.t(switchTo ? "branch.checkedOut" : "branch.created", { name }));
          setBranching(null);
        },
      }),
      h(ui.ConfirmDialog, {
        open: dropping !== null,
        onOpenChange: (open) => !busy && !open && setDropping(null),
        title: sdk.t("stash.dropTitle"),
        message: sdk.t("stash.dropMessage", { message: dropping ? dropping.subject : "" }),
        confirmLabel: sdk.t("branch.deleteConfirm"),
        cancelLabel: sdk.t("commit.cancel"),
        closeLabel: sdk.t("commit.close"),
        danger: true,
        busy,
        onConfirm: async () => {
          await act("stashAct", { commit: dropping.hash, action: "drop" }, sdk.t("stash.dropped"));
          setDropping(null);
        },
      }),
    );
  };
}
