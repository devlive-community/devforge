// The Git log window: a repository's commits newest first with the graph of their branches and
// merges beside them, and the selected commit's message and files; a double click on a file
// compares it before and after the commit. A UI module: the host passes its React and
// components; styling uses them and the design variables (`var(--df-…)`).
//
// Show History (the command `org.devlive.devforge.git.log.showHistory`, from the editor's and
// the project view's menus) narrows it to the commits that changed one file or folder.
//
// It asks the plugin's code (backend/src/history.rs): `heads`, `log {root, limit, all, path?}`,
// `details {root, commit}`, `compareAt {root, commit, path, orig}`; and looks again on
// `changed` (a commit, a checkout).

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

  function Details({ root, commit }) {
    const [details, setDetails] = useState(null);
    const [error, setError] = useState(null);
    const [active, setActive] = useState(null);

    useEffect(() => {
      let live = true;
      setDetails(null);
      setError(null);
      sdk.backend.call("details", { root, commit }).then(
        (answer) => live && setDetails(answer),
        (failed) => live && setError(failure(failed)),
      );
      return () => {
        live = false;
      };
    }, [root, commit]);

    const compare = (file) => {
      sdk.backend.call("compareAt", { root, commit, path: file.path, orig: file.orig }).then(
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
        h("div", { style: { whiteSpace: "pre-wrap", fontSize: 13, color: "var(--df-fg)", marginBottom: 6, userSelect: "text" } }, details.message),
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
        details.parents.length > 1 ? h("div", { style: muted }, sdk.t("log.parents", { parents: details.parents.map((p) => p.slice(0, 8)).join(", ") })) : null,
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
    const listRef = useRef(null);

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
      sdk.backend.call("log", { root, limit, all: scope === "all", path: file }).then(
        (answer) => {
          setLog(answer);
          setError(null);
        },
        (failed) => setError(failure(failed)),
      );
    }, [root, limit, scope, file]);

    // Show History: the repository holding the file, narrowed to it.
    useEffect(
      () =>
        sdk.onCommand("org.devlive.devforge.git.log.showHistory", (args) => {
          const path = (args && (args.path || (args.item && args.item.path))) || sdk.activeFile();
          if (path) {
            setFile(path);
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
      const lanes = commits.reduce((most, entry) => Math.max(most, entry.graph.width), 1);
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

    const onKeyDown = (event) => {
      if (commits.length === 0) return;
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
      { style: { display: "flex", alignItems: "center", gap: 6, padding: "4px 8px", borderBottom: "1px solid var(--df-border)", flexShrink: 0 } },
      heads && heads.length > 1
        ? h(ui.Select, {
            size: "sm",
            value: String(Math.min(index, heads.length - 1)),
            onValueChange: (value) => {
              setIndex(Number(value));
              setSelected(null);
              setLimit(PAGE);
            },
            options: heads.map((head, i) => ({ value: String(i), label: head.name })),
            "aria-label": sdk.t("toolwindow.log"),
          })
        : null,
      h(ui.Select, {
        size: "sm",
        value: scope,
        onValueChange: (value) => {
          setScope(value);
          setLimit(PAGE);
        },
        options: [
          { value: "all", label: sdk.t("log.all") },
          { value: "head", label: sdk.t("log.head") },
        ],
        "aria-label": sdk.t("log.all"),
      }),
      h(ui.Button, { size: "sm", variant: "ghost", disabled: !root, onClick: loadLog }, sdk.t("log.refresh")),
      file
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
      list = h("div", { style: { padding: 12, fontSize: 13, color: "var(--df-fg-subtle)" } }, sdk.t("log.empty"));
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
            h(Graph, { row: graph, width }),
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
          selected && root
            ? h(Details, { key: selected, root, commit: selected })
            : h("div", { style: { padding: 12, fontSize: 13, color: "var(--df-fg-subtle)" } }, sdk.t("log.pick")),
        ),
      ),
    );
  };
}
