// Publish Project: a project is made on GitHub, GitLab or Gitee for a folder that is on none of
// them yet, becomes a remote of its repository, and gets the branch checked out. Asks the plugin's
// code for `publishable`, `owners {host}` and `publish {root, host, name, ..}` (backend/src/publish.rs).

export function definePublish(sdk, shared) {
  const { React, ui } = sdk;
  const h = React.createElement;
  const { useEffect, useState } = React;
  const { failure, muted } = shared;
  const field = { display: "flex", flexDirection: "column", gap: 4, fontSize: 12 };

  /** The seconds since `busy` began. */
  function useSeconds(busy) {
    const [seconds, setSeconds] = useState(0);
    useEffect(() => {
      if (!busy) return undefined;
      setSeconds(0);
      const from = Date.now();
      const timer = setInterval(() => setSeconds(Math.floor((Date.now() - from) / 1000)), 1000);
      return () => clearInterval(timer);
    }, [busy]);
    return seconds;
  }

  /** `known` is the answer of `publishable`, with a folder and an account in it. */
  function Publish({ known, onClose, onPublished }) {
    const [root, setRoot] = useState(known.folders[0].root);
    const [host, setHost] = useState(known.accounts[0].host);
    const [name, setName] = useState(known.folders[0].proposed);
    const [description, setDescription] = useState("");
    const [hidden, setHidden] = useState(true);
    const [owner, setOwner] = useState("");
    const [owners, setOwners] = useState([]);
    const [ownersError, setOwnersError] = useState(null);
    const [busy, setBusy] = useState(false);
    const [error, setError] = useState(null);
    const [done, setDone] = useState(null);
    const seconds = useSeconds(busy);
    const folder = known.folders.find((f) => f.root === root);
    const account = known.accounts.find((a) => a.host === host);

    useEffect(() => {
      let live = true;
      setOwner("");
      setOwners([]);
      setOwnersError(null);
      sdk.backend.call("owners", { host }).then(
        (answer) => live && setOwners(answer.owners),
        (e) => live && setOwnersError(failure(e)),
      );
      return () => {
        live = false;
      };
    }, [host]);

    const go = async () => {
      setBusy(true);
      setError(null);
      try {
        setDone(await sdk.backend.call("publish", { root, host, name, description, private: hidden, owner: owner || null }));
        onPublished();
      } catch (e) {
        setError(failure(e));
      }
      setBusy(false);
    };

    if (done) {
      const what = done.pushed
        ? sdk.t("publish.pushed", { branch: done.branch, remote: done.remote })
        : done.problem
          ? sdk.t("publish.notPushed", { remote: done.remote, reason: failure(done.problem) })
          : sdk.t("publish.nothingToPush", { remote: done.remote });
      return h(
        ui.Modal,
        {
          open: true,
          onOpenChange: (next) => !next && onClose(),
          title: sdk.t("publish.done"),
          closeLabel: sdk.t("pulls.close"),
          size: "sm",
          footer: h(React.Fragment, null, h(ui.Button, { onClick: onClose }, sdk.t("pulls.close")), h(ui.Button, { variant: "primary", onClick: () => void sdk.openUrl(done.url) }, sdk.t("pulls.openInBrowser"))),
        },
        h("p", { style: { margin: 0, fontSize: 13, wordBreak: "break-all" } }, done.url),
        h("p", { role: "status", style: { margin: "8px 0 0", fontSize: 13, color: done.problem ? "var(--df-danger)" : "var(--df-fg-muted)" } }, what),
      );
    }

    const text = (label, value, onValueChange) => h("div", { style: field }, h("span", null, label), h(ui.Input, { value, onValueChange, disabled: busy, "aria-label": label }));
    const select = (label, value, onValueChange, options) => h("div", { style: field }, h("span", null, label), h(ui.Select, { value, onValueChange, options, disabled: busy, "aria-label": label }));
    const about = !folder.repository ? "publish.noRepository" : !folder.commits ? "publish.noCommits" : null;
    return h(
      ui.Modal,
      {
        open: true,
        onOpenChange: (next) => !busy && !next && onClose(),
        title: sdk.t("publish.title"),
        closeLabel: sdk.t("pulls.close"),
        size: "sm",
        busy,
        footer: h(
          React.Fragment,
          null,
          busy && seconds > 0 ? h("span", { style: { ...muted, marginRight: "auto" } }, sdk.t("publish.running", { seconds })) : null,
          h(ui.Button, { disabled: busy, onClick: onClose }, sdk.t("pulls.cancel")),
          h(ui.Button, { variant: "primary", loading: busy, disabled: !name.trim(), onClick: go }, sdk.t("publish.go")),
        ),
      },
      h(
        "div",
        { style: { display: "flex", flexDirection: "column", gap: 12 } },
        known.folders.length > 1
          ? select(sdk.t("publish.folder"), root, (next) => {
              setRoot(next);
              setName(known.folders.find((f) => f.root === next).proposed);
            }, known.folders.map((f) => ({ value: f.root, label: f.name })))
          : null,
        select(sdk.t("publish.account"), host, setHost, known.accounts.map((a) => ({ value: a.host, label: `${a.login} · ${a.host}` }))),
        select(sdk.t("publish.owner"), owner, setOwner, [{ value: "", label: account.login }, ...owners.map((o) => ({ value: o.id, label: o.name }))]),
        ownersError ? h("span", { style: muted }, sdk.t("publish.ownersFailed", { reason: ownersError })) : null,
        text(sdk.t("publish.name"), name, setName),
        text(sdk.t("publish.description"), description, setDescription),
        h(ui.Checkbox, { checked: hidden, onCheckedChange: setHidden, disabled: busy, label: sdk.t("publish.private") }),
        h("span", { style: muted }, about ? sdk.t(about) : sdk.t("publish.branch", { branch: folder.branch || "" })),
        error ? h("span", { role: "alert", style: { color: "var(--df-danger)", fontSize: 12 } }, error) : null,
      ),
    );
  }

  return { Publish };
}
