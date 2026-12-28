// The commit tool window: the changed files of the project's Git repositories, each with a
// check box, and below them the commit message. A UI module: the host passes its React and
// components; styling uses them and the design variables (`var(--df-…)`).
//
// The checked files are committed as they are now (or rolled back); a double click or Enter
// compares a file with the last commit. What it shows comes from the plugin's code
// (backend/src/lib.rs) through `backend.call`: `view`, `compare {root, path}`,
// `review` and `commit {root, message, paths, amend}`, `template {root}`, `lastMessage {root}`, `rollback {root, paths}`,
// `stash {root, message, paths}`. The code says `changed {root}` after it wrote to a repository; the window also looks again every
// few seconds while it is shown, and when the IDE window gets the focus.

/** A side of a comparison: a text, or a picture that may not be there. */
const sideOf = (given) => (typeof given === "string" ? { text: given } : { picture: given });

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
        ["conflicts", sdk.t("commit.conflicts"), repository.changes.filter((c) => c.kind === "conflict")],
        ["changes", sdk.t("commit.changes"), repository.changes.filter((c) => c.kind === "tracked")],
        ["unversioned", sdk.t("commit.unversioned"), repository.changes.filter((c) => c.kind === "untracked")],
      ];
      for (const [name, title, files] of groups) {
        if (files.length === 0) continue;
        const id = `${base}\u0000group:${name}`;
        const open = !collapsed.has(id);
        // Conflicts are not chosen for a commit: they are resolved.
        rows.push({ id, depth, kind: "group", text: title, detail: sdk.t("commit.count", { count: files.length }), expandable: true, open, files: name === "conflicts" ? [] : files, repository });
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
      box =
        change.kind === "conflict"
          ? h("span", { style: { width: 16, flexShrink: 0, textAlign: "center", color: "var(--df-danger)", fontWeight: 700 } }, "!")
          : h(ui.Checkbox, { checked: checked.has(row.id), onCheckedChange: () => onCheck([change], row.repository.root, !checked.has(row.id)) });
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

  /** What a push would do, `[{root, name, remote, branch, isNew, total, commits, behind}]`; null when closed. */
  function PushDialog({ pushes, busy, onClose, onPush }) {
    const [force, setForce] = useState(false);
    useEffect(() => setForce(false), [pushes]);
    const behind = (pushes || []).reduce((sum, push) => sum + push.behind, 0);
    const muted = { fontSize: 12, color: "var(--df-fg-muted)" };
    const cut = { overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" };
    return h(
      ui.Modal,
      {
        open: pushes !== null,
        onOpenChange: (open) => !busy && !open && onClose(),
        title: sdk.t("push.title"),
        closeLabel: sdk.t("commit.close"),
        busy,
        footer: h(
          React.Fragment,
          null,
          h(ui.Button, { disabled: busy, onClick: onClose }, sdk.t("commit.cancel")),
          h(
            ui.Button,
            { variant: force ? "danger" : "primary", loading: busy, disabled: behind > 0 && !force, onClick: () => onPush(force) },
            sdk.t(force ? "push.force" : "remote.push"),
          ),
        ),
      },
      h(
        "div",
        { style: { display: "flex", flexDirection: "column", gap: 10 } },
        h(
          "div",
          { role: "list", "aria-label": sdk.t("push.commits"), style: { height: 240, overflow: "auto", border: "1px solid var(--df-border)", borderRadius: 6, padding: "6px 0" } },
          (pushes || []).map((push) => [
            h(
              "div",
              { key: push.root, title: push.root, style: { ...cut, padding: "2px 10px", fontWeight: 600 } },
              `${pushes.length > 1 ? `${push.name}: ` : ""}${push.local} → ${push.remote}/${push.branch}`,
              push.isNew ? h("span", { style: { ...muted, fontWeight: 400, marginLeft: 8 } }, sdk.t("push.new")) : null,
            ),
            ...push.commits.map((commit) =>
              h(
                "div",
                { key: `${push.root} ${commit.hash}`, role: "listitem", title: commit.subject, style: { display: "flex", gap: 8, padding: "2px 10px 2px 20px" } },
                h("span", { style: { flex: 1, minWidth: 0, ...cut } }, commit.subject),
                h("span", { style: { ...muted, ...cut, maxWidth: 120 } }, commit.author),
                h("span", { style: { ...muted, fontFamily: "var(--font-mono)" } }, commit.hash.slice(0, 8)),
              ),
            ),
            push.total > push.commits.length
              ? h("div", { key: `${push.root} more`, style: { ...muted, padding: "2px 10px 2px 20px" } }, sdk.t("push.more", { count: push.total - push.commits.length }))
              : null,
          ]),
        ),
        behind > 0
          ? [
              h(ui.Banner, { key: "behind", tone: "warning" }, sdk.t("push.behind", { count: behind })),
              h(ui.Checkbox, { key: "force", checked: force, onCheckedChange: setForce, disabled: busy, label: sdk.t("push.forceLabel") }),
            ]
          : null,
      ),
    );
  }

  /** What was found in a commit before it is made: the user goes back or commits all the same. */
  function ReviewDialog({ found, busy, onClose, onCommit }) {
    // Kept while the dialog goes away.
    const kept = useRef(found);
    if (found) kept.current = found;
    const { message, secrets } = kept.current || { message: [], secrets: [] };
    const heading = (text) => h("div", { style: { fontWeight: 600, fontSize: 12 } }, text);
    const place = (one) => (one.line ? `${one.path}:${one.line}` : one.path);
    return h(
      ui.Modal,
      {
        open: found !== null,
        onOpenChange: (open) => !busy && !open && onClose(),
        title: sdk.t("review.title"),
        closeLabel: sdk.t("commit.close"),
        size: "md",
        busy,
        footer: h(
          React.Fragment,
          null,
          h(ui.Button, { disabled: busy, onClick: onClose }, sdk.t("review.back")),
          h(ui.Button, { variant: secrets.length > 0 ? "danger" : "primary", loading: busy, onClick: onCommit }, sdk.t("review.commit")),
        ),
      },
      h(
        "div",
        { style: { display: "flex", flexDirection: "column", gap: 12, fontSize: 13 } },
        message.length > 0
          ? h("div", { style: { display: "flex", flexDirection: "column", gap: 4 } }, heading(sdk.t("review.message")), ...message.map((one) => h("div", { key: one.key }, sdk.t(one.key, one.params))))
          : null,
        secrets.length > 0
          ? h(
              "div",
              { style: { display: "flex", flexDirection: "column", gap: 4 } },
              heading(sdk.t("review.secrets")),
              h("div", { style: { color: "var(--df-fg-muted)" } }, sdk.t("review.secrets.hint")),
              h(
                "div",
                { style: { maxHeight: 240, overflow: "auto", display: "flex", flexDirection: "column", gap: 2 } },
                ...secrets.map((one) =>
                  h(
                    "button",
                    {
                      key: `${one.root}:${place(one)}`,
                      type: "button",
                      title: place(one),
                      onClick: () => {
                        onClose();
                        void sdk.openFile(`${one.root}/${one.path}`, one.line ? { line: one.line - 1, from: 0, to: 0 } : undefined);
                      },
                      style: { display: "flex", gap: 8, border: "none", background: "none", padding: "2px 0", color: "var(--df-fg)", textAlign: "left", cursor: "pointer" },
                    },
                    h("span", { style: { fontFamily: "var(--font-mono)", overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" } }, place(one)),
                    h("span", { style: { color: "var(--df-fg-muted)", flexShrink: 0, marginLeft: "auto" } }, sdk.t(`review.secret.${one.kind}`)),
                  ),
                ),
              ),
            )
          : null,
      ),
    );
  }

  const LINE_COLORS = { "+": "var(--df-success)", "-": "var(--df-danger)", "@": "var(--df-info)" };

  /** What a patch does, file by file: the user chooses the files and applies them. */
  function PatchDialog({ patch, repositories, onClose, onApplied }) {
    const [root, setRoot] = useState(null);
    const [view, setView] = useState(null);
    const [chosen, setChosen] = useState(() => new Set());
    const [at, setAt] = useState(0);
    const [merge, setMerge] = useState(false);
    const [busy, setBusy] = useState(false);
    const [error, setError] = useState(null);

    const take = (next, where) => {
      setView(next);
      setRoot(where);
      setChosen(new Set(next.files.flatMap((file, i) => (file.fits === "done" ? [] : [i]))));
      setAt(0);
      setMerge(false);
      setError(null);
    };
    useEffect(() => {
      if (patch) take(patch.view, patch.root);
    }, [patch]);

    const change = async (where) => {
      setBusy(true);
      try {
        take(await sdk.backend.call("patchView", { root: where, source: patch.source }), where);
      } catch (failed) {
        setError(failure(failed));
      } finally {
        setBusy(false);
      }
    };
    const apply = async () => {
      setBusy(true);
      try {
        // Else the editor would keep its own text over what the patch writes.
        await sdk.saveFiles();
        const answer = await sdk.backend.call("patchApply", { root, source: patch.source, files: [...chosen], merge });
        ui.toast(answer.conflicts ? { tone: "warning", title: sdk.t("patch.conflicts") } : { tone: "success", title: sdk.t("patch.applied", { count: chosen.size }) });
        onApplied();
      } catch (failed) {
        setError(failure(failed));
      } finally {
        setBusy(false);
      }
    };

    const files = view ? view.files : [];
    const unfit = files.some((file, i) => file.fits === "no" && chosen.has(i));
    const shown = files[at];
    const toggle = (i) =>
      setChosen((current) => {
        const next = new Set(current);
        if (!next.delete(i)) next.add(i);
        return next;
      });
    return h(
      ui.Modal,
      {
        open: patch !== null,
        onOpenChange: (open) => !busy && !open && onClose(),
        title: sdk.t("patch.title"),
        closeLabel: sdk.t("commit.close"),
        size: "lg",
        busy,
        footer: h(
          React.Fragment,
          null,
          h("div", { style: { marginRight: "auto" } }, h(ui.Checkbox, { checked: merge, onCheckedChange: setMerge, disabled: busy || !unfit, label: sdk.t("patch.merge") })),
          h(ui.Button, { disabled: busy, onClick: onClose }, sdk.t("commit.cancel")),
          h(ui.Button, { variant: "primary", loading: busy, disabled: chosen.size === 0 || (unfit && !merge), onClick: () => void apply() }, sdk.t("patch.apply")),
        ),
      },
      h(
        "div",
        { style: { display: "flex", flexDirection: "column", gap: 8, height: 420, fontSize: 13 } },
        repositories.length > 1
          ? h(ui.Select, { "aria-label": sdk.t("patch.repository"), value: root, disabled: busy, onValueChange: (where) => void change(where), options: repositories.map((r) => ({ value: r.root, label: r.name })) })
          : null,
        error ? h(ui.Banner, { tone: "danger", closeLabel: sdk.t("commit.close"), onClose: () => setError(null) }, error) : null,
        h(
          "div",
          { style: { display: "flex", flex: 1, minHeight: 0, border: "1px solid var(--df-border)", borderRadius: 6, overflow: "hidden" } },
          h(
            "div",
            { role: "list", "aria-label": sdk.t("patch.files"), style: { width: 260, flexShrink: 0, overflow: "auto", borderRight: "1px solid var(--df-border)", padding: "4px 0" } },
            files.map((file, i) => {
              const { name, dir } = split(file.path);
              return h(
                "div",
                { key: i, role: "listitem", style: { display: "flex", alignItems: "center", gap: 6, padding: "2px 8px", background: i === at ? "var(--df-active)" : "transparent" } },
                h(ui.Checkbox, { checked: chosen.has(i), disabled: busy, onCheckedChange: () => toggle(i), "aria-label": file.path }),
                h(
                  "button",
                  {
                    type: "button",
                    title: file.orig ? `${file.orig} → ${file.path}` : file.path,
                    onClick: () => setAt(i),
                    style: { display: "flex", flex: 1, minWidth: 0, alignItems: "baseline", gap: 6, border: "none", background: "none", padding: 0, font: "inherit", textAlign: "left", cursor: "default", whiteSpace: "nowrap" },
                  },
                  h("span", { style: { color: COLORS[file.state], textDecoration: file.state === "deleted" ? "line-through" : "none", overflow: "hidden", textOverflow: "ellipsis" } }, name),
                  h("span", { style: { flex: 1, fontSize: 12, color: "var(--df-fg-subtle)", overflow: "hidden", textOverflow: "ellipsis" } }, dir),
                  file.fits === "yes"
                    ? h("span", { style: { fontSize: 12, color: "var(--df-fg-muted)" } }, `+${file.added} −${file.removed}`)
                    : h("span", { style: { fontSize: 12, color: file.fits === "no" ? "var(--df-danger)" : "var(--df-fg-subtle)" } }, sdk.t(file.fits === "no" ? "patch.unfit" : "patch.done")),
                ),
              );
            }),
          ),
          h(
            "div",
            { style: { flex: 1, minWidth: 0, display: "flex", flexDirection: "column" } },
            shown && shown.fits === "no"
              ? h("div", { style: { padding: "6px 10px", fontSize: 12, color: "var(--df-danger)", borderBottom: "1px solid var(--df-border)", overflowWrap: "anywhere", userSelect: "text" } }, sdk.t("patch.reason", { reason: shown.reason || "" }))
              : null,
            h(
              "pre",
              { "aria-label": sdk.t("patch.preview"), tabIndex: 0, style: { flex: 1, minHeight: 0, margin: 0, padding: 10, overflow: "auto", fontFamily: "var(--font-mono)", fontSize: 12, lineHeight: 1.5, userSelect: "text", outline: "none" } },
              shown
                ? shown.binary
                  ? sdk.t("patch.binary")
                  : [...shown.text.split("\n").map((line, i) => h("div", { key: i, style: { color: LINE_COLORS[line[0]] || "var(--df-fg-muted)", minHeight: "1.5em" } }, line)), shown.cut ? h("div", { key: "cut", style: { color: "var(--df-fg-subtle)" } }, sdk.t("patch.cut")) : null]
                : null,
            ),
          ),
        ),
      ),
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
    // Whether commits name the issue their branch was made for.
    const [naming, setNaming] = useState(true);
    const [busy, setBusy] = useState(false);
    // Whether the IDE's AI is writing the message.
    const [writing, setWriting] = useState(false);
    const [confirming, setConfirming] = useState(false);
    // What the push the user asked for would do; null while there is none.
    const [pushing, setPushing] = useState(null);
    // The message of the changes about to be put aside; null while nobody asked.
    const [stashing, setStashing] = useState(null);
    // What was found in the commit about to be made, and whether to push it; null while nothing.
    const [found, setFound] = useState(null);
    // Where the menu of patches is open, the patch looked at, and the one being pasted.
    const [patchMenu, setPatchMenu] = useState(null);
    const [patch, setPatch] = useState(null);
    const [pasting, setPasting] = useState(null);
    // The repository whose operation the user asked to abort.
    const [aborting, setAborting] = useState(null);
    // Files seen before: new ones get their box set (tracked changes checked, others not).
    const seen = useRef(new Set());
    const treeRef = useRef(null);

    /** Whether the error shown is of reading the changes: what an action said stays. */
    const unread = useRef(false);
    const load = useCallback(() => {
      sdk.backend.call("view").then(
        (next) => {
          setView(next);
          if (unread.current) setError(null);
          unread.current = false;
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
        (failed) => {
          unread.current = true;
          setError(failure(failed));
        },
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
          paths: repository.changes.filter((c) => c.kind !== "conflict" && checked.has(keyOf(repository.root, c.path))).map((c) => c.path),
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

    /** Opens the merge editor on a conflicted file; marks it resolved with what the user applies. */
    const merge = useCallback(async (row) => {
      const change = row.change;
      const root = row.repository.root;
      try {
        const sides = await sdk.backend.call("mergeSides", { root, path: change.path });
        if (sides.ours === null || sides.theirs === null) {
          setError(sdk.t("conflict.deleted", { path: change.path }));
          return;
        }
        const name = (key, value) => (value ? sdk.t(`conflict.${key}Named`, { name: value }) : sdk.t(`conflict.${key}`));
        const text = await sdk.showMerge({
          title: sdk.t("conflict.title", { path: change.path }),
          ours: { title: name("ours", sides.oursName), text: sides.ours },
          base: { title: sdk.t("conflict.base"), text: sides.base || "" },
          theirs: { title: name("theirs", sides.theirsName), text: sides.theirs },
        });
        if (text === null) return;
        await sdk.backend.call("resolve", { root, path: change.path, text });
        setError(null);
        ui.toast({ tone: "success", title: sdk.t("conflict.resolved", { path: change.path }) });
      } catch (failed) {
        setError(failure(failed));
      } finally {
        load();
      }
    }, [load]);

    const acceptSide = async (row, side) => {
      setBusy(true);
      try {
        await sdk.backend.call("acceptSide", { root: row.repository.root, paths: [row.change.path], side });
        setError(null);
      } catch (failed) {
        setError(failure(failed));
      } finally {
        setBusy(false);
        load();
      }
    };

    /** Takes a conflicted file as it is now, edited by hand, for resolved. */
    const markResolved = async (row) => {
      setBusy(true);
      try {
        await sdk.backend.call("markResolved", { root: row.repository.root, paths: [row.change.path] });
        setError(null);
      } catch (failed) {
        setError(failure(failed));
      } finally {
        setBusy(false);
        load();
      }
    };

    /** Aborts (`abort`) or goes on with (`proceed`) the operation in progress at `root`. */
    const operate = async (method, root) => {
      setBusy(true);
      try {
        await sdk.backend.call(method, { root });
        setError(null);
      } catch (failed) {
        setError(failure(failed));
      } finally {
        setBusy(false);
        setAborting(null);
        load();
      }
    };

    const compare = useCallback((row) => {
      const change = row.change;
      if (!change) return;
      sdk.backend.call("compare", { root: row.repository.root, path: change.path }).then(
        (answer) => {
          setError(null);
          sdk.showDiff({
            title: sdk.t("commit.diff.title", { path: change.path }),
            left: { title: sdk.t("commit.diff.head"), ...sideOf(answer.before) },
            right: { title: sdk.t("commit.diff.now"), ...sideOf(answer.after) },
          });
        },
        (failed) => setError(failure(failed)),
      );
    }, []);

    /** Opens a file: the merge editor for a conflict, else its comparison with HEAD. */
    const open = useCallback((row) => (row.change && row.change.kind === "conflict" ? merge(row) : compare(row)), [merge, compare]);

    /** The repository amending applies to: the one with checked files, else the only one. */
    const amendRoot = () => (chosen.length === 1 ? chosen[0].root : view && view.repositories.length === 1 ? view.repositories[0].root : null);

    const switchAmend = (on) => {
      setAmend(on);
      const root = amendRoot();
      if (on && message.trim() === "" && root) {
        sdk.backend.call("lastMessage", { root }).then((last) => setMessage(last || ""), () => {});
      }
    };

    // New messages begin with the text of git's `commit.template`.
    const template = useRef("");
    const first = view && view.repositories.length > 0 ? view.repositories[0].root : null;
    useEffect(() => {
      if (!first) return;
      sdk.backend.call("template", { root: first }).then(
        (text) => {
          setMessage((current) => (current === template.current ? text : current));
          template.current = text;
        },
        () => {},
      );
    }, [first]);

    const issueOf = (root) => (view ? (view.repositories.find((r) => r.root === root) || {}).issue || null : null);
    /** The issues of the branches committed to. */
    const issues = [...new Set((chosen.length > 0 ? chosen.map((c) => c.root) : view && view.repositories.length === 1 ? [view.repositories[0].root] : []).map(issueOf).filter(Boolean))];

    /** Repositories a commit ends a merge, cherry-pick or revert of: they commit with no file chosen. */
    const concluding = view ? view.repositories.filter((r) => r.operation && r.operation !== "rebase").map((r) => r.root) : [];

    const commit = async (andPush, sure = false) => {
      let targets = chosen.length > 0 ? chosen : amend && amendRoot() ? [{ root: amendRoot(), paths: [] }] : [];
      if (!amend) {
        for (const root of concluding) if (!targets.some((t) => t.root === root)) targets = [...targets, { root, paths: [] }];
      }
      if (targets.length === 0) return;
      setBusy(true);
      try {
        // Git takes the files on disk.
        await sdk.saveFiles();
        if (!sure) {
          const answers = await Promise.all(targets.map((target) => sdk.backend.call("review", { root: target.root, message, paths: target.paths, amend })));
          const secrets = answers.flatMap((answer, at) => answer.secrets.map((one) => ({ ...one, root: targets[at].root })));
          if (answers[0].message.length > 0 || secrets.length > 0) {
            setFound({ message: answers[0].message, secrets, andPush });
            return;
          }
        }
        setFound(null);
        let last = null;
        for (const target of targets) {
          last = await sdk.backend.call("commit", { root: target.root, message, paths: target.paths, amend, ...(naming && !amend && issueOf(target.root) ? { issue: issueOf(target.root) } : {}) });
        }
        ui.toast({
          tone: "success",
          title: amend ? sdk.t("commit.amended", { summary: last.summary }) : sdk.t("commit.committed", { count: chosenCount, summary: last.summary }),
        });
        setMessage(template.current);
        setAmend(false);
        setError(null);
        if (andPush) {
          setBusy(false);
          await remoteOpAfterCommit(targets.map((t) => t.root));
          return;
        }
      } catch (failed) {
        setError(failure(failed));
      } finally {
        setBusy(false);
        load();
      }
    };

    /** Has the IDE's AI write the message from what the chosen files change. */
    const writeMessage = async () => {
      if (!sdk.ai || chosen.length === 0) return;
      setWriting(true);
      try {
        const diffs = [];
        for (const target of chosen) diffs.push(await sdk.backend.call("diff", { root: target.root, paths: target.paths }));
        const written = await sdk.ai.commitMessage(diffs.join("\n"), chosen[0].root);
        setMessage(written);
        setError(null);
      } catch (failed) {
        setError(failure(failed));
      } finally {
        setWriting(false);
      }
    };

    /** Pushes `roots` once the commit is in, with the view as it is now. */
    const remoteOpAfterCommit = async (roots) => {
      setBusy(true);
      try {
        const pushed = [];
        for (const root of roots) {
          const answer = await sdk.backend.call("push", { root });
          pushed.push(`${answer.remote}/${answer.branch}`);
        }
        ui.toast({ tone: "success", title: sdk.t("remote.pushed", { to: pushed.join(", ") }) });
      } catch (failed) {
        setError(failure(failed));
      } finally {
        setBusy(false);
        load();
      }
    };

    /**
     * Fetches, updates (pulls) or pushes `roots` (every repository when left out): those with
     * an upstream to update from, those with a branch to push. A push first shows its commits.
     */
    const remoteOp = async (method, roots, { shown = false, force = false } = {}) => {
      const repositories = (view ? view.repositories : []).filter((r) => {
        if (roots && !roots.includes(r.root)) return false;
        if (method === "pull") return r.branch && r.branch.upstream;
        if (method === "push") return r.branch && r.branch.name && r.branch.commit && (!r.branch.upstream || r.branch.ahead > 0);
        return true;
      });
      if (repositories.length === 0) {
        ui.toast({ title: sdk.t(method === "push" ? "remote.nothingToPush" : method === "pull" ? "remote.noUpstream" : "remote.noRemotes") });
        return;
      }
      if (method === "push" && !shown) {
        setBusy(true);
        try {
          const found = [];
          for (const { root, name, branch } of repositories) {
            found.push({ root, name, local: branch.name, ...(await sdk.backend.call("outgoing", { root })) });
          }
          setPushing(found);
          setError(null);
        } catch (failed) {
          setError(failure(failed));
        } finally {
          setBusy(false);
        }
        return;
      }
      setBusy(true);
      try {
        if (method === "pull") await sdk.saveFiles();
        let conflicts = false;
        const pushed = [];
        for (const repository of repositories) {
          const answer = await sdk.backend.call(method, { root: repository.root, force });
          if (answer && answer.conflicts) conflicts = true;
          if (method === "push") pushed.push(`${answer.remote}/${answer.branch}`);
        }
        if (conflicts) ui.toast({ tone: "warning", title: sdk.t("remote.conflicts") });
        else if (method === "push") ui.toast({ tone: "success", title: sdk.t("remote.pushed", { to: pushed.join(", ") }) });
        else ui.toast({ tone: "success", title: sdk.t(method === "pull" ? "remote.updated" : "remote.fetched") });
        setError(null);
      } catch (failed) {
        setError(failure(failed));
      } finally {
        setBusy(false);
        setPushing(null);
        load();
      }
    };

    const askStash = () => {
      if (chosenCount === 0) ui.toast({ title: sdk.t("stash.nothing") });
      else setStashing("");
    };

    /** The chosen files as a patch: written to a file, or copied. */
    const makePatch = async (copy) => {
      if (chosenCount === 0) return void ui.toast({ title: sdk.t("patch.nothing") });
      try {
        await sdk.saveFiles();
        // Each repository has its own.
        const texts = [];
        for (const target of chosen) {
          const several = chosen.length > 1 ? `${split(target.root.replace(/\\/g, "/")).name}-` : "";
          const to = copy ? undefined : await sdk.saveFile(`${several}changes.patch`);
          if (to === null) return;
          const made = await sdk.backend.call("patch", { root: target.root, paths: target.paths, to });
          if (copy) texts.push(made.text);
        }
        if (copy) await navigator.clipboard.writeText(texts.join(""));
        ui.toast({ tone: "success", title: sdk.t(copy ? "patch.copied" : "patch.saved") });
        setError(null);
      } catch (failed) {
        setError(failure(failed));
      }
    };

    /** Shows what the patch of `source` does, in the first repository it fits. */
    const lookAt = async (source) => {
      setBusy(true);
      try {
        await sdk.saveFiles();
        let best = null;
        for (const { root } of view.repositories) {
          const found = { root, source, view: await sdk.backend.call("patchView", { root, source }) };
          const fit = found.view.files.filter((file) => file.fits !== "no").length;
          if (!best || fit > best.fit) best = { ...found, fit };
        }
        setPasting(null);
        setPatch(best);
        setError(null);
      } catch (failed) {
        if (source.text === undefined) setError(failure(failed));
        else setPasting({ text: source.text, error: failure(failed) });
      } finally {
        setBusy(false);
      }
    };
    const patchFromFile = async () => {
      const file = await sdk.pickFile();
      if (file) await lookAt({ file });
    };
    const patchFromClipboard = async () => {
      // Pasted by hand where the clipboard cannot be read.
      const text = await navigator.clipboard.readText().catch(() => "");
      if (text.trim() === "") setPasting({ text: "", error: null });
      else await lookAt({ text });
    };

    /** Puts the chosen files aside. */
    const stash = async () => {
      setBusy(true);
      try {
        await sdk.saveFiles();
        for (const target of chosen) await sdk.backend.call("stash", { ...target, message: stashing });
        ui.toast({ tone: "success", title: sdk.t("stash.done", { count: chosenCount }) });
        setError(null);
      } catch (failed) {
        setError(failure(failed));
      } finally {
        setBusy(false);
        setStashing(null);
        load();
      }
    };

    // Fetch, Update, Push and Stash from the VCS menu and their keys. One that opened the window
    // waits until the repositories are known.
    const [ordered, setOrdered] = useState(null);
    useEffect(() => {
      const stops = [
        ["fetch", "fetch"],
        ["update", "pull"],
        ["push", "push"],
        ["stash", "stash"],
        ["createPatch", "createPatch"],
        ["applyPatch", "applyPatch"],
        ["pastePatch", "pastePatch"],
      ].map(([command, method]) => sdk.onCommand(`org.devlive.devforge.git.commit.${command}`, () => setOrdered({ method })));
      return () => stops.forEach((stop) => stop && stop());
    }, []);
    useEffect(() => {
      if (!ordered || !view) return;
      setOrdered(null);
      if (ordered.method === "stash") askStash();
      else if (ordered.method === "createPatch") void makePatch(false);
      else if (view.repositories.length === 0 && ordered.method.endsWith("Patch")) ui.toast({ title: sdk.t("commit.empty.title") });
      else if (ordered.method === "applyPatch") void patchFromFile();
      else if (ordered.method === "pastePatch") void patchFromClipboard();
      else void remoteOp(ordered.method);
    }, [ordered, view]);

    const rollback = async () => {
      setBusy(true);
      try {
        // Else the editor would keep what is rolled back, as unsaved text.
        await sdk.saveFiles();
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
          if (row.change) open(row);
          else if (row.expandable) toggleOpen(row);
          return;
        default:
      }
    };

    const active = activeIndex >= 0 ? rows[activeIndex] : null;
    const single = view && view.repositories.length === 1 ? view.repositories[0] : null;
    const toolbar = h(
      "div",
      { style: { display: "flex", alignItems: "center", flexWrap: "wrap", gap: 4, padding: "4px 8px", borderBottom: "1px solid var(--df-border)", flexShrink: 0 } },
      h(ui.Button, { size: "sm", variant: "ghost", disabled: !view, onClick: load }, sdk.t("commit.refresh")),
      active && active.change && active.change.kind === "conflict"
        ? [
            h(ui.Button, { key: "merge", size: "sm", variant: "ghost", disabled: busy, onClick: () => void merge(active) }, sdk.t("conflict.merge")),
            h(ui.Button, { key: "ours", size: "sm", variant: "ghost", disabled: busy, onClick: () => void acceptSide(active, "ours") }, sdk.t("conflict.acceptOurs")),
            h(ui.Button, { key: "theirs", size: "sm", variant: "ghost", disabled: busy, onClick: () => void acceptSide(active, "theirs") }, sdk.t("conflict.acceptTheirs")),
            h(ui.Button, { key: "mark", size: "sm", variant: "ghost", disabled: busy, onClick: () => void markResolved(active) }, sdk.t("conflict.markResolved")),
          ]
        : h(ui.Button, { size: "sm", variant: "ghost", disabled: !active || !active.change, onClick: () => compare(active) }, sdk.t("commit.compare")),
      h(ui.Button, { size: "sm", variant: "ghost", disabled: chosenCount === 0 || busy, onClick: () => setConfirming(true) }, sdk.t("commit.rollback")),
      h(ui.Button, { size: "sm", variant: "ghost", disabled: chosenCount === 0 || busy, onClick: askStash }, sdk.t("commit.stash")),
      h(
        ui.Button,
        {
          size: "sm",
          variant: "ghost",
          disabled: !view || view.repositories.length === 0 || busy,
          "aria-haspopup": "menu",
          onClick: (event) => {
            const box = event.currentTarget.getBoundingClientRect();
            setPatchMenu({ x: box.left, y: box.bottom });
          },
        },
        sdk.t("patch.menu"),
      ),
      h("span", { style: { width: 1, height: 16, background: "var(--df-border)", margin: "0 2px" } }),
      h(ui.Button, { size: "sm", variant: "ghost", disabled: !view || busy, onClick: () => void remoteOp("fetch") }, sdk.t("remote.fetch")),
      h(ui.Button, { size: "sm", variant: "ghost", disabled: !view || busy, onClick: () => void remoteOp("pull") }, sdk.t("remote.update")),
      h(ui.Button, { size: "sm", variant: "ghost", disabled: !view || busy, onClick: () => void remoteOp("push") }, sdk.t("remote.push")),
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
          h(Row, { key: row.id, row, active: row.id === activeId, checked, onToggleOpen: toggleOpen, onCheck: check, onPick: (picked) => setActiveId(picked.id), onCompare: open }),
        ),
      );
    }

    const canCommit = !busy && message.trim() !== "" && message !== template.current && (chosenCount > 0 || (amend && amendRoot() !== null) || (!amend && concluding.length > 0));

    // What git is in the middle of, per repository: a line with how to go on or back.
    const operations = view
      ? view.repositories
          .filter((r) => r.operation)
          .map((r) => {
            const left = r.changes.filter((c) => c.kind === "conflict").length;
            return h(
              "div",
              {
                key: r.root,
                role: "status",
                style: { display: "flex", alignItems: "center", gap: 6, padding: "4px 8px", borderBottom: "1px solid var(--df-border)", background: "var(--df-warning-soft)", fontSize: 12, flexShrink: 0 },
              },
              h(
                "span",
                { style: { flex: 1, minWidth: 0, overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" }, title: r.root },
                (view.repositories.length > 1 ? `${r.name}: ` : "") +
                  sdk.t(`operation.${r.operation}`) +
                  " · " +
                  (left > 0 ? sdk.t("operation.conflicts", { count: left }) : sdk.t(r.operation === "rebase" ? "operation.readyContinue" : "operation.readyCommit")),
              ),
              h(ui.Button, { size: "sm", variant: "ghost", disabled: busy || left > 0, onClick: () => void operate("proceed", r.root) }, sdk.t("operation.continue")),
              h(ui.Button, { size: "sm", variant: "ghost", disabled: busy, onClick: () => setAborting(r) }, sdk.t("operation.abort")),
            );
          })
      : [];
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
                  void commit(false);
                }
              },
            }),
            h(
              "div",
              // In a narrow window the buttons go below the box rather than squeeze its label.
              { style: { display: "flex", flexWrap: "wrap", alignItems: "center", justifyContent: "flex-end", gap: 8 } },
              h("div", { style: { marginRight: "auto", whiteSpace: "nowrap" } }, h(ui.Checkbox, { checked: amend, onCheckedChange: switchAmend, label: sdk.t("commit.amend"), disabled: busy })),
              issues.length > 0 && !amend
                ? h("div", { style: { marginRight: "auto", whiteSpace: "nowrap" } }, h(ui.Checkbox, { checked: naming, onCheckedChange: setNaming, label: sdk.t("commit.nameIssue", { issues: issues.join(", ") }), disabled: busy }))
                : null,
              sdk.ai
                ? h(
                    ui.Button,
                    { size: "sm", variant: "ghost", disabled: busy || writing || chosenCount === 0, loading: writing, onClick: () => void writeMessage() },
                    sdk.t("commit.writeMessage"),
                  )
                : null,
              h(ui.Button, { size: "sm", variant: "ghost", disabled: !canCommit, onClick: () => void commit(true) }, sdk.t("commit.commitAndPush")),
              h(ui.Button, { size: "sm", variant: "primary", disabled: !canCommit, loading: busy, onClick: () => void commit(false) }, sdk.t("commit.commit")),
            ),
          )
        : null;

    return h(
      "div",
      { style: { display: "flex", flexDirection: "column", flex: 1, minHeight: 0, height: "100%" } },
      toolbar,
      ...operations,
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
      patchMenu
        ? h(ui.ContextMenu, {
            at: patchMenu,
            keyboard: true,
            onClose: () => setPatchMenu(null),
            entries: [
              { kind: "item", id: "save", label: sdk.t("patch.save"), disabled: chosenCount === 0, onSelect: () => void makePatch(false) },
              { kind: "item", id: "copy", label: sdk.t("patch.copy"), disabled: chosenCount === 0, onSelect: () => void makePatch(true) },
              { kind: "separator" },
              { kind: "item", id: "file", label: sdk.t("patch.fromFile"), onSelect: () => void patchFromFile() },
              { kind: "item", id: "clipboard", label: sdk.t("patch.fromClipboard"), onSelect: () => void patchFromClipboard() },
            ],
          })
        : null,
      h(PatchDialog, { patch, repositories: view ? view.repositories : [], onClose: () => setPatch(null), onApplied: () => (setPatch(null), load()) }),
      h(
        ui.Modal,
        {
          open: pasting !== null,
          onOpenChange: (open) => !busy && !open && setPasting(null),
          title: sdk.t("patch.pasteTitle"),
          closeLabel: sdk.t("commit.close"),
          size: "md",
          busy,
          footer: h(
            React.Fragment,
            null,
            h(ui.Button, { disabled: busy, onClick: () => setPasting(null) }, sdk.t("commit.cancel")),
            h(ui.Button, { variant: "primary", loading: busy, disabled: !pasting || pasting.text.trim() === "", onClick: () => void lookAt({ text: pasting.text }) }, sdk.t("patch.next")),
          ),
        },
        h(
          "div",
          { style: { display: "flex", flexDirection: "column", gap: 8 } },
          h(ui.Textarea, { value: pasting ? pasting.text : "", onValueChange: (text) => setPasting({ text, error: null }), rows: 14, "aria-label": sdk.t("patch.paste"), placeholder: sdk.t("patch.paste"), disabled: busy }),
          h("div", { role: "alert", style: { minHeight: 18, fontSize: 12, color: "var(--df-danger)" } }, pasting ? pasting.error : null),
        ),
      ),
      h(ReviewDialog, {
        found,
        busy,
        onClose: () => setFound(null),
        onCommit: () => void commit(found.andPush, true),
      }),
      h(PushDialog, {
        pushes: pushing,
        busy,
        onClose: () => setPushing(null),
        onPush: (force) =>
          void remoteOp(
            "push",
            pushing.map((push) => push.root),
            { shown: true, force },
          ),
      }),
      h(
        ui.Modal,
        {
          open: stashing !== null,
          onOpenChange: (open) => !busy && !open && setStashing(null),
          title: sdk.t("stash.title", { count: chosenCount }),
          description: sdk.t("stash.message"),
          closeLabel: sdk.t("commit.close"),
          size: "sm",
          busy,
          footer: h(
            React.Fragment,
            null,
            h(ui.Button, { disabled: busy, onClick: () => setStashing(null) }, sdk.t("commit.cancel")),
            h(ui.Button, { variant: "primary", loading: busy, onClick: () => void stash() }, sdk.t("stash.confirm")),
          ),
        },
        h(ui.Input, {
          value: stashing || "",
          onValueChange: setStashing,
          placeholder: sdk.t("stash.name"),
          "aria-label": sdk.t("stash.name"),
          autoFocus: true,
          disabled: busy,
          onKeyDown: (event) => {
            if (event.key !== "Enter" || event.nativeEvent.isComposing) return;
            event.preventDefault();
            void stash();
          },
        }),
      ),
      h(ui.ConfirmDialog, {
        open: aborting !== null,
        onOpenChange: (next) => !busy && !next && setAborting(null),
        title: aborting ? sdk.t(`operation.abortTitle.${aborting.operation}`) : "",
        message: sdk.t("operation.abortMessage"),
        confirmLabel: sdk.t("operation.abort"),
        cancelLabel: sdk.t("commit.cancel"),
        closeLabel: sdk.t("commit.close"),
        danger: true,
        busy,
        onConfirm: () => aborting && void operate("abort", aborting.root),
      }),
    );
  };
}
