// The commit tool window: the changed files of the project's Git repositories, each with a
// check box, and below them the commit message. A UI module: the host passes its React and
// components; styling uses them and the design variables (`var(--df-…)`).
//
// The checked files are committed as they are now (or rolled back); a double click or Enter
// compares a file with the last commit. What it shows comes from the plugin's code
// (backend/src/lib.rs) through `backend.call`: `view`, `compare {root, path}`,
// `commit {root, message, paths, amend}`, `lastMessage {root}`, `rollback {root, paths}`. The
// code says `changed {root}` after it wrote to a repository; the window also looks again every
// few seconds while it is shown, and when the IDE window gets the focus.

export default function define(sdk) {
  const { React, ui } = sdk;
  const h = React.createElement;
  const { useCallback, useEffect, useMemo, useRef, useState } = React;

  const ROW = 24;
  const INDENT = 14;
  const POLL_MS = 5000;

  const COLORS = {
    added: "var(--df-success)",
    modified: "var(--df-info)",
    renamed: "var(--df-info)",
    deleted: "var(--df-fg-subtle)",
    unversioned: "var(--df-warning)",
    conflict: "var(--df-danger)",
  };

  /** A message of the plugin for a failed call: its own text for the code, else a general one. */
  function failure(error) {
    const code = (error && error.code) || "unknown";
    const key = `error.${code}`;
    const text = sdk.t(key, (error && error.params) || {});
    return text === key ? sdk.t("error.unknown", { code }) : text;
  }

  const keyOf = (root, path) => `${root}\u0000${path}`;

  function split(path) {
    const at = path.lastIndexOf("/");
    return at < 0 ? { name: path, dir: "" } : { name: path.slice(at + 1), dir: path.slice(0, at) };
  }

  function Chevron({ open }) {
    return h(
      "svg",
      {
        width: 12,
        height: 12,
        viewBox: "0 0 12 12",
        "aria-hidden": true,
        style: { flexShrink: 0, transform: open ? "rotate(90deg)" : "none", transition: "transform 120ms" },
      },
      h("path", { d: "M4.5 2.5 8 6l-3.5 3.5", fill: "none", stroke: "currentColor", strokeWidth: 1.4, strokeLinecap: "round", strokeLinejoin: "round" }),
    );
  }

  function branchText(branch) {
    if (!branch) return "";
    const parts = [branch.name || sdk.t("commit.detached")];
    if (branch.ahead > 0) parts.push(sdk.t("commit.ahead", { count: branch.ahead }));
    if (branch.behind > 0) parts.push(sdk.t("commit.behind", { count: branch.behind }));
    return parts.join(" ");
  }

  /** The rows on screen: repositories (when there are several), their groups and files. */
  function rowsOf(view, collapsed) {
    const rows = [];
    const several = view.repositories.length > 1;
    for (const repository of view.repositories) {
      let depth = 0;
      const base = repository.root;
      if (several) {
        const open = !collapsed.has(base);
        rows.push({ id: base, depth: 0, kind: "repository", text: repository.name, detail: branchText(repository.branch), expandable: true, open, files: repository.changes, repository });
        if (!open) continue;
        depth = 1;
      }
      const groups = [
        ["changes", sdk.t("commit.changes"), repository.changes.filter((c) => c.kind !== "untracked")],
        ["unversioned", sdk.t("commit.unversioned"), repository.changes.filter((c) => c.kind === "untracked")],
      ];
      for (const [name, title, files] of groups) {
        if (files.length === 0) continue;
        const id = `${base}\u0000group:${name}`;
        const open = !collapsed.has(id);
        rows.push({ id, depth, kind: "group", text: title, detail: sdk.t("commit.count", { count: files.length }), expandable: true, open, files, repository });
        if (!open) continue;
        for (const change of files) {
          rows.push({ id: keyOf(base, change.path), depth: depth + 1, kind: "file", change, repository });
        }
      }
    }
    return rows;
  }

  /** The state of a set of files' boxes: all, none or some of them checked. */
  function stateOf(files, root, checked) {
    let on = 0;
    for (const change of files) if (checked.has(keyOf(root, change.path))) on++;
    return on === 0 ? false : on === files.length ? true : "mixed";
  }

  function Row({ row, active, checked, onToggleOpen, onCheck, onPick, onCompare }) {
    const change = row.change;
    let box;
    let label;
    if (change) {
      const { name, dir } = split(change.path);
      const state = change.state === "renamed" ? sdk.t("commit.state.renamed", { orig: change.orig }) : sdk.t(`commit.state.${change.state}`);
      box = h(ui.Checkbox, { checked: checked.has(row.id), onCheckedChange: () => onCheck([change], row.repository.root, !checked.has(row.id)) });
      label = [
        h(
          "span",
          {
            key: "name",
            title: `${change.path} — ${state}`,
            style: {
              overflow: "hidden",
              textOverflow: "ellipsis",
              color: COLORS[change.state] || "var(--df-fg)",
              textDecoration: change.state === "deleted" ? "line-through" : "none",
            },
          },
          name,
        ),
        dir ? h("span", { key: "dir", style: { fontSize: 12, color: "var(--df-fg-subtle)", overflow: "hidden", textOverflow: "ellipsis" } }, dir) : null,
      ];
    } else {
      const state = stateOf(row.files, row.repository.root, checked);
      box = row.files.length > 0 ? h(ui.Checkbox, { checked: state, onCheckedChange: () => onCheck(row.files, row.repository.root, state !== true) }) : null;
      label = [
        h("span", { key: "text", style: { fontWeight: 500, overflow: "hidden", textOverflow: "ellipsis" } }, row.text),
        h("span", { key: "detail", style: { fontSize: 12, color: "var(--df-fg-subtle)" } }, row.detail),
      ];
    }
    return h(
      "div",
      {
        id: `git-row-${encodeURIComponent(row.id)}`,
        role: "treeitem",
        "aria-level": row.depth + 1,
        "aria-expanded": row.expandable ? row.open : undefined,
        "aria-selected": active,
        onMouseDown: () => onPick(row),
        onClick: () => (row.expandable ? onToggleOpen(row) : undefined),
        onDoubleClick: () => (change ? onCompare(row) : undefined),
        style: {
          display: "flex",
          alignItems: "center",
          gap: 6,
          height: ROW,
          paddingLeft: 8 + row.depth * INDENT,
          paddingRight: 8,
          fontSize: 13,
          cursor: "default",
          whiteSpace: "nowrap",
          color: "var(--df-fg)",
          background: active ? "var(--df-active)" : "transparent",
        },
      },
      row.expandable
        ? h("span", { style: { display: "inline-flex", color: "var(--df-fg-muted)" } }, h(Chevron, { open: row.open }))
        : h("span", { style: { width: 12, flexShrink: 0 } }),
      box ? h("span", { onClick: (event) => event.stopPropagation(), onMouseDown: (event) => event.stopPropagation(), style: { display: "inline-flex" } }, box) : null,
      ...label,
    );
  }

  return function CommitWindow() {
    const [view, setView] = useState(null);
    const [error, setError] = useState(null);
    const [checked, setChecked] = useState(() => new Set());
    const [collapsed, setCollapsed] = useState(() => new Set());
    const [activeId, setActiveId] = useState(null);
    const [message, setMessage] = useState("");
    const [amend, setAmend] = useState(false);
    const [busy, setBusy] = useState(false);
    const [confirming, setConfirming] = useState(false);
    // Files seen before: new ones get their box set (tracked changes checked, others not).
    const seen = useRef(new Set());
    const treeRef = useRef(null);

    const load = useCallback(() => {
      sdk.backend.call("view").then(
        (next) => {
          setView(next);
          setError(null);
          const present = new Set();
          const added = [];
          for (const repository of next.repositories) {
            for (const change of repository.changes) {
              const key = keyOf(repository.root, change.path);
              present.add(key);
              if (!seen.current.has(key) && change.kind === "tracked") added.push(key);
            }
          }
          seen.current = present;
          setChecked((current) => {
            const kept = new Set([...current].filter((key) => present.has(key)));
            for (const key of added) kept.add(key);
            return kept;
          });
        },
        (failed) => setError(failure(failed)),
      );
    }, []);

    useEffect(() => {
      load();
      const stop = sdk.backend.on("changed", load);
      const tick = setInterval(() => {
        if (document.visibilityState === "visible") load();
      }, POLL_MS);
      window.addEventListener("focus", load);
      return () => {
        stop();
        clearInterval(tick);
        window.removeEventListener("focus", load);
      };
    }, [load]);

    const rows = useMemo(() => (view ? rowsOf(view, collapsed) : []), [view, collapsed]);
    const activeIndex = rows.findIndex((row) => row.id === activeId);

    /** The checked files of each repository: `[{root, paths}]`. */
    const chosen = useMemo(() => {
      if (!view) return [];
      return view.repositories
        .map((repository) => ({
          root: repository.root,
          paths: repository.changes.filter((c) => checked.has(keyOf(repository.root, c.path))).map((c) => c.path),
        }))
        .filter((entry) => entry.paths.length > 0);
    }, [view, checked]);
    const chosenCount = chosen.reduce((sum, entry) => sum + entry.paths.length, 0);

    const check = useCallback((files, root, on) => {
      setChecked((current) => {
        const next = new Set(current);
        for (const change of files) {
          const key = keyOf(root, change.path);
          if (on) next.add(key);
          else next.delete(key);
        }
        return next;
      });
    }, []);

    const toggleOpen = useCallback((row) => {
      setCollapsed((current) => {
        const next = new Set(current);
        if (next.has(row.id)) next.delete(row.id);
        else next.add(row.id);
        return next;
      });
    }, []);

    const compare = useCallback((row) => {
      const change = row.change;
      if (!change) return;
      sdk.backend.call("compare", { root: row.repository.root, path: change.path }).then(
        (answer) => {
          setError(null);
          sdk.showDiff({
            title: sdk.t("commit.diff.title", { path: change.path }),
            left: { title: sdk.t("commit.diff.head"), text: answer.before },
            right: { title: sdk.t("commit.diff.now"), text: answer.after },
          });
        },
        (failed) => setError(failure(failed)),
      );
    }, []);

    /** The repository amending applies to: the one with checked files, else the only one. */
    const amendRoot = () => (chosen.length === 1 ? chosen[0].root : view && view.repositories.length === 1 ? view.repositories[0].root : null);

    const switchAmend = (on) => {
      setAmend(on);
      const root = amendRoot();
      if (on && message.trim() === "" && root) {
        sdk.backend.call("lastMessage", { root }).then((last) => setMessage(last || ""), () => {});
      }
    };

    const commit = async () => {
      const targets = chosen.length > 0 ? chosen : amend && amendRoot() ? [{ root: amendRoot(), paths: [] }] : [];
      if (targets.length === 0) return;
      setBusy(true);
      try {
        let last = null;
        for (const target of targets) {
          last = await sdk.backend.call("commit", { root: target.root, message, paths: target.paths, amend });
        }
        ui.toast({
          tone: "success",
          title: amend ? sdk.t("commit.amended", { summary: last.summary }) : sdk.t("commit.committed", { count: chosenCount, summary: last.summary }),
        });
        setMessage("");
        setAmend(false);
        setError(null);
      } catch (failed) {
        setError(failure(failed));
      } finally {
        setBusy(false);
        load();
      }
    };

    const rollback = async () => {
      setBusy(true);
      try {
        for (const target of chosen) await sdk.backend.call("rollback", target);
        setError(null);
      } catch (failed) {
        setError(failure(failed));
      } finally {
        setBusy(false);
        setConfirming(false);
        load();
      }
    };

    useEffect(() => {
      if (activeIndex < 0 || !treeRef.current) return;
      const top = activeIndex * ROW;
      const box = treeRef.current;
      if (top < box.scrollTop) box.scrollTop = top;
      else if (top + ROW > box.scrollTop + box.clientHeight) box.scrollTop = top + ROW - box.clientHeight;
    }, [activeIndex]);

    const onKeyDown = (event) => {
      if (rows.length === 0) return;
      const index = activeIndex < 0 ? 0 : activeIndex;
      const row = rows[index];
      const move = (to) => {
        event.preventDefault();
        setActiveId(rows[Math.max(0, Math.min(rows.length - 1, to))].id);
      };
      switch (event.key) {
        case "ArrowDown":
          return move(activeIndex < 0 ? 0 : index + 1);
        case "ArrowUp":
          return move(index - 1);
        case "Home":
          return move(0);
        case "End":
          return move(rows.length - 1);
        case "ArrowRight":
          event.preventDefault();
          if (row.expandable && !row.open) toggleOpen(row);
          else if (row.open) move(index + 1);
          return;
        case "ArrowLeft": {
          event.preventDefault();
          if (row.expandable && row.open) return toggleOpen(row);
          for (let i = index - 1; i >= 0; i--) {
            if (rows[i].depth < row.depth) return setActiveId(rows[i].id);
          }
          return;
        }
        case " ":
          event.preventDefault();
          if (row.change) check([row.change], row.repository.root, !checked.has(row.id));
          else if (row.files) check(row.files, row.repository.root, stateOf(row.files, row.repository.root, checked) !== true);
          return;
        case "Enter":
          event.preventDefault();
          if (row.change) compare(row);
          else if (row.expandable) toggleOpen(row);
          return;
        default:
      }
    };

    const active = activeIndex >= 0 ? rows[activeIndex] : null;
    const single = view && view.repositories.length === 1 ? view.repositories[0] : null;
    const toolbar = h(
      "div",
      { style: { display: "flex", alignItems: "center", gap: 4, padding: "4px 8px", borderBottom: "1px solid var(--df-border)", flexShrink: 0 } },
      h(ui.Button, { size: "sm", variant: "ghost", disabled: !view, onClick: load }, sdk.t("commit.refresh")),
      h(ui.Button, { size: "sm", variant: "ghost", disabled: !active || !active.change, onClick: () => compare(active) }, sdk.t("commit.compare")),
      h(ui.Button, { size: "sm", variant: "ghost", disabled: chosenCount === 0 || busy, onClick: () => setConfirming(true) }, sdk.t("commit.rollback")),
      single
        ? h("span", { title: single.root, style: { marginLeft: "auto", fontSize: 12, color: "var(--df-fg-muted)", whiteSpace: "nowrap", overflow: "hidden", textOverflow: "ellipsis" } }, branchText(single.branch))
        : null,
    );

    const total = view ? view.repositories.reduce((sum, r) => sum + r.changes.length, 0) : 0;
    let body;
    if (error && !view) {
      body = h(ui.Empty, { title: sdk.t("commit.failed"), description: error, action: h(ui.Button, { size: "sm", onClick: load }, sdk.t("commit.retry")) });
    } else if (!view) {
      body = h("div", { style: { display: "flex", flex: 1, alignItems: "center", justifyContent: "center", color: "var(--df-fg-muted)" } }, h(ui.Spinner, null));
    } else if (view.repositories.length === 0) {
      body = h(ui.Empty, { title: sdk.t("commit.empty.title"), description: sdk.t("commit.empty.description") });
    } else if (total === 0) {
      body = h("div", { style: { flex: 1, padding: 12, fontSize: 13, color: "var(--df-fg-subtle)" } }, sdk.t("commit.clean"));
    } else {
      body = h(
        "div",
        {
          ref: treeRef,
          role: "tree",
          tabIndex: 0,
          "aria-label": sdk.t("toolwindow.commit"),
          "aria-activedescendant": active ? `git-row-${encodeURIComponent(active.id)}` : undefined,
          onKeyDown,
          style: { flex: 1, minHeight: 0, overflow: "auto", outline: "none", padding: "4px 0" },
        },
        rows.map((row) =>
          h(Row, { key: row.id, row, active: row.id === activeId, checked, onToggleOpen: toggleOpen, onCheck: check, onPick: (picked) => setActiveId(picked.id), onCompare: compare }),
        ),
      );
    }

    const canCommit = !busy && message.trim() !== "" && (chosenCount > 0 || (amend && amendRoot() !== null));
    const footer =
      view && view.repositories.length > 0
        ? h(
            "div",
            { style: { display: "flex", flexDirection: "column", gap: 6, padding: 8, borderTop: "1px solid var(--df-border)", flexShrink: 0 } },
            h(ui.Textarea, {
              value: message,
              onValueChange: setMessage,
              rows: 4,
              placeholder: sdk.t("commit.message"),
              "aria-label": sdk.t("commit.message"),
              disabled: busy,
              onKeyDown: (event) => {
                if (event.key === "Enter" && (event.metaKey || event.ctrlKey) && canCommit) {
                  event.preventDefault();
                  void commit();
                }
              },
            }),
            h(
              "div",
              { style: { display: "flex", alignItems: "center", gap: 8 } },
              h(ui.Checkbox, { checked: amend, onCheckedChange: switchAmend, label: sdk.t("commit.amend"), disabled: busy }),
              h("span", { style: { flex: 1 } }),
              h(ui.Button, { size: "sm", variant: "primary", disabled: !canCommit, loading: busy, onClick: () => void commit() }, sdk.t("commit.commit")),
            ),
          )
        : null;

    return h(
      "div",
      { style: { display: "flex", flexDirection: "column", flex: 1, minHeight: 0, height: "100%" } },
      toolbar,
      error && view ? h(ui.Banner, { tone: "danger", closeLabel: sdk.t("commit.close"), onClose: () => setError(null) }, error) : null,
      body,
      footer,
      h(ui.ConfirmDialog, {
        open: confirming,
        onOpenChange: (open) => !busy && setConfirming(open),
        title: sdk.t("commit.rollback.title"),
        message: sdk.t("commit.rollback.message", { count: chosenCount }),
        confirmLabel: sdk.t("commit.rollback.confirm"),
        cancelLabel: sdk.t("commit.cancel"),
        closeLabel: sdk.t("commit.close"),
        danger: true,
        busy,
        onConfirm: () => void rollback(),
      }),
    );
  };
}
