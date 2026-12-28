// The branch widget in the status bar: the branch the project's repository has checked out; a
// click lists the branches to check out (a remote one through a local branch following it),
// makes a new one or deletes one, or opens the repository's working trees. A UI module: the host passes its React and components.
//
// It asks the plugin's code (backend/src/lib.rs): `heads`, `branches {root}`,
// `checkout {root, name}`, `newBranch {root, name, switch}`, `deleteBranch {root, name, force}`,
// `worktrees {root}`, `newWorktree {root, path, branch, new}`, `removeWorktree {root, path, force}`;
// and looks again on `changed`, every few seconds while shown and when the window gets focus.

export default function define(sdk) {
  const { React, ui } = sdk;
  const h = React.createElement;
  const { useCallback, useEffect, useState } = React;

  const POLL_MS = 10000;

  function failure(error) {
    const code = (error && error.code) || "unknown";
    const key = `error.${code}`;
    const text = sdk.t(key, (error && error.params) || {});
    return text === key ? sdk.t("error.unknown", { code }) : text;
  }

  function BranchIcon() {
    return h(
      "svg",
      { width: 12, height: 12, viewBox: "0 0 16 16", "aria-hidden": true, style: { flexShrink: 0 } },
      h("path", {
        d: "M5 3.5v9M5 12.5a1.5 1.5 0 1 0 0 .01M5 3.5a1.5 1.5 0 1 0 0-.01M11 5.5a1.5 1.5 0 1 0 0-.01M11 5.5c0 3-6 2.5-6 5.5",
        fill: "none",
        stroke: "currentColor",
        strokeWidth: 1.4,
        strokeLinecap: "round",
      }),
    );
  }

  function headText(branch) {
    if (!branch) return "";
    if (branch.name) return branch.name;
    return sdk.t("branch.detached", { commit: (branch.commit || "").slice(0, 8) });
  }

  // Rows take the host's popup row look; the one under the pointer takes the focus, so one row
  // is highlighted at a time.
  const focusOnHover = (event) => event.currentTarget.focus();
  const sectionStyle = { padding: "6px 8px 2px", fontSize: 11, fontWeight: 600, color: "var(--df-fg-subtle)" };

  const separator = (path) => (path.includes("\\") ? "\\" : "/");

  /** The working trees of a repository: opened, removed, and made. */
  function Worktrees({ repository, given, onClose }) {
    const [trees, setTrees] = useState(given.worktrees);
    const [kind, setKind] = useState("new");
    const [name, setName] = useState("");
    const [existing, setExisting] = useState("");
    // The folder typed or chosen; until then it follows the branch.
    const [folder, setFolder] = useState(null);
    const [openAfter, setOpenAfter] = useState(true);
    const [busy, setBusy] = useState(false);
    const [removing, setRemoving] = useState(null);

    const held = new Set(trees.map((tree) => tree.branch).filter(Boolean));
    const localOf = (branch) => (branch.remote ? branch.name.slice(branch.name.indexOf("/") + 1) : branch.name);
    const names = new Set(given.branches.filter((b) => !b.remote).map((b) => b.name));
    // A remote branch that has a local one is offered as that.
    const free = given.branches.filter((b) => !held.has(localOf(b)) && !(b.remote && names.has(localOf(b))));
    const branch = kind === "new" ? name.trim() : existing;
    const chosen = kind === "new" ? null : free.find((b) => b.name === existing);
    const suffix = (chosen ? localOf(chosen) : branch).replace(/[^\p{L}\p{N}._-]+/gu, "-");
    const path = folder === null ? (suffix ? `${given.base}-${suffix}` : "") : folder;

    const complain = (failed) => ui.toast({ tone: "danger", title: failure(failed) });
    const reload = () => sdk.backend.call("worktrees", { root: repository.root }).then((answer) => setTrees(answer.worktrees));
    const openTree = (at) => sdk.openProject(at).catch(complain);

    const create = () => {
      if (!branch || !path.trim() || busy) return;
      setBusy(true);
      sdk.backend
        .call("newWorktree", { root: repository.root, path: path.trim(), branch, new: kind === "new" })
        .then(async (made) => {
          ui.toast({ tone: "success", title: sdk.t("worktree.created", { path: made.path }) });
          setName("");
          setExisting("");
          setFolder(null);
          await reload();
          if (openAfter) await openTree(made.path);
        })
        .catch(complain)
        .finally(() => setBusy(false));
    };

    const remove = () => {
      const { path: at, force } = removing;
      setBusy(true);
      sdk.backend
        .call("removeWorktree", { root: repository.root, path: at, force })
        .then(async () => {
          setRemoving(null);
          ui.toast({ tone: "success", title: sdk.t("worktree.removed", { path: at }) });
          await reload();
        })
        .catch((failed) => {
          if (failed && failed.code === "git.worktree-changed") return setRemoving({ path: at, force: true });
          setRemoving(null);
          complain(failed);
        })
        .finally(() => setBusy(false));
    };

    const browse = () =>
      sdk.pickFolder().then((parent) => {
        if (!parent) return;
        const base = given.base.split(/[\\/]/).pop();
        setFolder(`${parent.replace(/[\\/]$/, "")}${separator(parent)}${suffix ? `${base}-${suffix}` : base}`);
      }, complain);

    const badge = (text) => h("span", { style: { fontSize: 11, color: "var(--df-fg-subtle)", flexShrink: 0 } }, text);
    const treeRow = (tree) =>
      h(
        "li",
        { key: tree.path, style: { display: "flex", alignItems: "center", gap: 8, padding: "6px 8px", borderBottom: "1px solid var(--df-border)" } },
        h(
          "div",
          { style: { flex: 1, minWidth: 0 } },
          h(
            "div",
            { style: { display: "flex", alignItems: "baseline", gap: 8 } },
            h("span", { style: { fontWeight: 600, overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" } }, tree.branch || sdk.t("branch.detached", { commit: tree.commit })),
            tree.current ? badge(sdk.t("worktree.current")) : null,
            tree.main ? badge(sdk.t("worktree.main")) : null,
            tree.locked ? badge(sdk.t("worktree.locked")) : null,
            tree.missing ? badge(sdk.t("worktree.missing")) : null,
          ),
          h("div", { title: tree.path, style: { fontSize: 12, color: "var(--df-fg-muted)", overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" } }, tree.path),
        ),
        tree.current || tree.missing
          ? null
          : h(ui.Button, { size: "sm", disabled: busy, "aria-label": sdk.t("worktree.openLabel", { path: tree.path }), onClick: () => openTree(tree.path) }, sdk.t("worktree.open")),
        tree.current || tree.main
          ? null
          : h(ui.Button, { size: "sm", disabled: busy, "aria-label": sdk.t("worktree.removeLabel", { path: tree.path }), onClick: () => setRemoving({ path: tree.path, force: false }) }, sdk.t("worktree.remove")),
      );

    const line = { display: "flex", alignItems: "center", gap: 8 };
    return h(
      React.Fragment,
      null,
      h(
        ui.Modal,
        { open: true, onOpenChange: (next) => !busy && !next && onClose(), title: sdk.t("worktree.title", { name: repository.name }), closeLabel: sdk.t("commit.close"), size: "lg", busy },
        h(
          "div",
          { style: { display: "flex", flexDirection: "column", gap: 10, height: 400, fontSize: 13 } },
          h("div", { style: { fontSize: 12, color: "var(--df-fg-muted)" } }, sdk.t("worktree.about")),
          h("ul", { "aria-label": sdk.t("worktree.list"), style: { flex: 1, minHeight: 0, overflow: "auto", margin: 0, padding: 0, listStyle: "none", border: "1px solid var(--df-border)", borderRadius: 6 } }, trees.map(treeRow)),
          h("div", { style: { fontWeight: 600 } }, sdk.t("worktree.new")),
          h(
            "div",
            { style: line },
            h(
              "div",
              { style: { width: 150, flexShrink: 0 } },
              h(ui.Select, {
                size: "sm",
                value: kind,
                onValueChange: setKind,
                options: [
                  { value: "new", label: sdk.t("worktree.newBranch") },
                  { value: "existing", label: sdk.t("worktree.existing"), disabled: free.length === 0 },
                ],
                "aria-label": sdk.t("worktree.kind"),
              }),
            ),
            h(
              "div",
              { style: { flex: 1, minWidth: 0 } },
              kind === "new"
                ? h(ui.Input, { size: "sm", value: name, onValueChange: setName, placeholder: sdk.t("branch.name"), "aria-label": sdk.t("branch.name") })
                : h(ui.Select, { size: "sm", value: existing, onValueChange: setExisting, options: free.map((b) => ({ value: b.name, label: b.name })), placeholder: sdk.t("worktree.branch"), "aria-label": sdk.t("worktree.branch") }),
            ),
          ),
          h(
            "div",
            { style: line },
            h("div", { style: { flex: 1, minWidth: 0 } }, h(ui.Input, { size: "sm", value: path, onValueChange: setFolder, placeholder: sdk.t("worktree.folder"), "aria-label": sdk.t("worktree.folder") })),
            h(ui.Button, { size: "sm", disabled: busy, onClick: browse }, sdk.t("worktree.browse")),
          ),
          h(
            "div",
            { style: line },
            h(ui.Checkbox, { checked: openAfter, onCheckedChange: setOpenAfter, label: sdk.t("worktree.openAfter") }),
            h("span", { style: { flex: 1 } }),
            h(ui.Button, { size: "sm", variant: "primary", disabled: !branch || !path.trim(), loading: busy, onClick: create }, sdk.t("worktree.create")),
          ),
        ),
      ),
      h(ui.ConfirmDialog, {
        open: removing !== null,
        onOpenChange: (next) => !busy && !next && setRemoving(null),
        title: sdk.t("worktree.removeTitle"),
        message: removing ? sdk.t(removing.force ? "worktree.forceMessage" : "worktree.removeMessage", { path: removing.path }) : "",
        confirmLabel: sdk.t("worktree.remove"),
        cancelLabel: sdk.t("commit.cancel"),
        closeLabel: sdk.t("commit.close"),
        danger: true,
        busy,
        onConfirm: remove,
      }),
    );
  }

  return function BranchWidget() {
    const [heads, setHeads] = useState(null);
    const [index, setIndex] = useState(0);
    const [open, setOpen] = useState(false);
    const [branches, setBranches] = useState(null);
    const [naming, setNaming] = useState(false);
    const [name, setName] = useState("");
    const [switchTo, setSwitchTo] = useState(true);
    const [busy, setBusy] = useState(false);
    // The branch to delete, and whether it needs forcing.
    const [deleting, setDeleting] = useState(null);
    // What the dialog of the working trees starts with, while it is open.
    const [worktrees, setWorktrees] = useState(null);

    const load = useCallback(() => {
      sdk.backend.call("heads").then(
        (next) => setHeads(next.repositories),
        () => setHeads([]),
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

    const repository = heads && heads.length > 0 ? heads[Math.min(index, heads.length - 1)] : null;

    const loadBranches = useCallback(() => {
      if (!repository) return;
      setBranches(null);
      sdk.backend.call("branches", { root: repository.root }).then(
        (answer) => setBranches(answer.branches),
        (failed) => {
          setBranches([]);
          ui.toast({ tone: "danger", title: failure(failed) });
        },
      );
    }, [repository && repository.root]);

    useEffect(() => {
      if (open) loadBranches();
      else {
        setNaming(false);
        setName("");
      }
    }, [open, loadBranches]);

    if (!heads || heads.length === 0 || !repository) return null;

    const act = (method, params, done) => {
      setBusy(true);
      // Git sees the files on disk, and a checkout may replace them.
      sdk
        .saveFiles()
        .then(() => sdk.backend.call(method, { root: repository.root, ...params }))
        .then(
          () => {
            if (done) done();
            load();
          },
          (failed) => {
            if (failed && failed.code === "git.branch-not-merged" && method === "deleteBranch") {
              setDeleting({ name: params.name, force: true });
              return;
            }
            ui.toast({ tone: "danger", title: failure(failed) });
          },
        )
        .finally(() => setBusy(false));
    };

    const checkout = (branch) => {
      setOpen(false);
      act("checkout", { name: branch.name }, () => ui.toast({ tone: "success", title: sdk.t("branch.checkedOut", { name: branch.name }) }));
    };

    const create = () => {
      const wanted = name.trim();
      if (!wanted) return;
      act("newBranch", { name: wanted, switch: switchTo }, () => {
        setOpen(false);
        if (switchTo) ui.toast({ tone: "success", title: sdk.t("branch.checkedOut", { name: wanted }) });
      });
    };

    // Asked for before the dialog opens, so that it is complete at once.
    const showWorktrees = () => {
      setOpen(false);
      const root = repository.root;
      Promise.all([sdk.backend.call("worktrees", { root }), sdk.backend.call("branches", { root })]).then(
        ([answer, known]) => setWorktrees({ repository, given: { ...answer, branches: known.branches } }),
        (failed) => ui.toast({ tone: "danger", title: failure(failed) }),
      );
    };

    const row = (branch) =>
      h(
        "div",
        { key: branch.name, style: { display: "flex", alignItems: "center", gap: 2 } },
        h(
          "button",
          {
            type: "button",
            className: ui.popupItem,
            "aria-disabled": busy || branch.current || undefined,
            style: { flex: 1, minWidth: 0 },
            onMouseEnter: focusOnHover,
            onClick: () => !busy && !branch.current && checkout(branch),
          },
          h("span", { style: { width: 14, flexShrink: 0, textAlign: "center" } }, branch.current ? "✓" : ""),
          h("span", { style: { overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap", fontWeight: branch.current ? 600 : 400 } }, branch.name),
          branch.ahead > 0 || branch.behind > 0
            ? h("span", { className: ui.popupMuted, style: { fontSize: 11 } }, [branch.ahead > 0 ? `↑${branch.ahead}` : "", branch.behind > 0 ? `↓${branch.behind}` : ""].join(" ").trim())
            : null,
        ),
        !branch.current
          ? h(
              "button",
              {
                type: "button",
                "aria-label": sdk.t("branch.compare", { name: branch.name }),
                title: sdk.t("branch.compare", { name: branch.name }),
                className: ui.popupItem,
                style: { width: 24, flexShrink: 0, justifyContent: "center", padding: 0 },
                onMouseEnter: focusOnHover,
                onClick: () => {
                  setOpen(false);
                  const current = (branches || []).find((other) => other.current);
                  sdk
                    .run("org.devlive.devforge.git.log.compareBranches", { root: repository.root, base: current ? current.name : "HEAD", branch: branch.name })
                    .catch((failed) => ui.toast({ tone: "danger", title: failure(failed) }));
                },
              },
              "⇄",
            )
          : null,
        !branch.remote && !branch.current
          ? h(
              "button",
              {
                type: "button",
                "aria-label": sdk.t("branch.delete", { name: branch.name }),
                title: sdk.t("branch.delete", { name: branch.name }),
                className: ui.popupItem,
                style: { width: 24, flexShrink: 0, justifyContent: "center", padding: 0 },
                onMouseEnter: focusOnHover,
                disabled: busy,
                onClick: () => setDeleting({ name: branch.name, force: false }),
              },
              "×",
            )
          : null,
      );

    const local = (branches || []).filter((b) => !b.remote);
    const remote = (branches || []).filter((b) => b.remote);
    const content = h(
      "div",
      { style: { width: 300, maxHeight: 420, overflow: "auto", padding: 4, fontSize: 13 } },
      heads.length > 1
        ? h(
            "div",
            { style: { padding: 4 } },
            h(ui.Select, {
              size: "sm",
              value: String(Math.min(index, heads.length - 1)),
              onValueChange: (value) => setIndex(Number(value)),
              options: heads.map((head, i) => ({ value: String(i), label: `${head.name} · ${headText(head.branch)}` })),
              "aria-label": sdk.t("branch.title"),
            }),
          )
        : null,
      naming
        ? h(
            "div",
            { style: { display: "flex", flexDirection: "column", gap: 6, padding: 6 } },
            h("div", { style: { fontSize: 12, color: "var(--df-fg-muted)" } }, sdk.t("branch.newTitle", { base: headText(repository.branch) })),
            h(ui.Input, {
              size: "sm",
              value: name,
              onValueChange: setName,
              placeholder: sdk.t("branch.name"),
              "aria-label": sdk.t("branch.name"),
              autoFocus: true,
              onKeyDown: (event) => {
                if (event.key === "Enter") {
                  event.preventDefault();
                  create();
                }
              },
            }),
            h(
              "div",
              { style: { display: "flex", alignItems: "center", gap: 8 } },
              h(ui.Checkbox, { checked: switchTo, onCheckedChange: setSwitchTo, label: sdk.t("branch.switch") }),
              h("span", { style: { flex: 1 } }),
              h(ui.Button, { size: "sm", variant: "primary", disabled: name.trim() === "", loading: busy, onClick: create }, sdk.t("branch.create")),
            ),
          )
        : h(
            "button",
            { type: "button", className: ui.popupItem, onMouseEnter: focusOnHover, onClick: () => setNaming(true) },
            h("span", { style: { width: 14, textAlign: "center" } }, "+"),
            sdk.t("branch.new"),
          ),
      h(
        "button",
        { type: "button", className: ui.popupItem, onMouseEnter: focusOnHover, onClick: showWorktrees },
        h("span", { style: { width: 14 } }),
        sdk.t("branch.worktrees"),
      ),
      h("div", { className: ui.popupSeparator }),
      branches === null
        ? h("div", { style: { display: "flex", justifyContent: "center", padding: 12 } }, h(ui.Spinner, null))
        : [
            local.length > 0 ? h("div", { key: "local", style: sectionStyle }, sdk.t("branch.local")) : null,
            ...local.map(row),
            remote.length > 0 ? h("div", { key: "remote", style: sectionStyle }, sdk.t("branch.remote")) : null,
            ...remote.map(row),
          ],
    );

    const trigger = h(
      "button",
      {
        type: "button",
        title: repository.root,
        style: { display: "inline-flex", alignItems: "center", gap: 4, padding: "1px 6px", background: "transparent", border: 0, font: "inherit", color: "var(--df-fg-muted)", cursor: "default", maxWidth: 240 },
      },
      h(BranchIcon, null),
      h("span", { style: { overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" } }, headText(repository.branch)),
    );

    return h(
      React.Fragment,
      null,
      worktrees ? h(Worktrees, { ...worktrees, onClose: () => setWorktrees(null) }) : null,
      h(ui.Popover, { open, onOpenChange: setOpen, label: sdk.t("branch.title"), placement: "top-end", content }, trigger),
      h(ui.ConfirmDialog, {
        open: deleting !== null,
        onOpenChange: (next) => !busy && !next && setDeleting(null),
        title: deleting ? sdk.t("branch.deleteTitle", { name: deleting.name }) : "",
        message: deleting ? sdk.t(deleting.force ? "branch.forceMessage" : "branch.deleteMessage", { name: deleting.name }) : "",
        confirmLabel: sdk.t("branch.deleteConfirm"),
        cancelLabel: sdk.t("commit.cancel"),
        closeLabel: sdk.t("commit.close"),
        danger: true,
        busy,
        onConfirm: () => {
          const target = deleting;
          act("deleteBranch", { name: target.name, force: target.force }, () => {
            setDeleting(null);
            loadBranches();
          });
        },
      }),
    );
  };
}
