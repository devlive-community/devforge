// What the Pull Requests and Issues windows have in common: signing in, a conversation with its
// box for a comment (sent with the call `method`), and their looks.

export function defineShared(sdk) {
  const { React, ui } = sdk;
  const h = React.createElement;
  const { useState } = React;

  function failure(error) {
    const code = (error && error.code) || "unknown";
    const key = `error.${code}`;
    const text = sdk.t(key, (error && error.params) || {});
    return text === key ? sdk.t("error.unknown", { code }) : text;
  }

  // Dates in the language of the interface, which may change while the window is open.
  let dates = null;
  const dateFormat = {
    format: (date) => {
      const language = document.documentElement.lang;
      if (!dates || dates.language !== language) dates = { language, format: new Intl.DateTimeFormat(language, { dateStyle: "medium", timeStyle: "short" }) };
      return dates.format.format(date);
    },
  };
  const formatDate = (iso) => {
    const date = new Date(iso);
    return Number.isNaN(date.getTime()) ? "" : dateFormat.format(date);
  };
  const keyOf = (repository) => `${repository.root}\n${repository.remote}`;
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

  function Conversation({ method, repository, number, comments, error, onAdded }) {
    const [text, setText] = useState("");
    const [busy, setBusy] = useState(false);
    const [problem, setProblem] = useState(null);
    const post = async () => {
      setBusy(true);
      setProblem(null);
      try {
        const comment = await sdk.backend.call(method, { root: repository.root, remote: repository.remote, number, body: text });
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

  /** The end of a list that goes on: `onMore` reads the next page. */
  function More({ onMore }) {
    const [busy, setBusy] = useState(false);
    const [error, setError] = useState(null);
    const read = async () => {
      setBusy(true);
      setError(null);
      try {
        await onMore();
      } catch (e) {
        setError(failure(e));
      }
      setBusy(false);
    };
    return h(
      "div",
      { style: { display: "flex", flexDirection: "column", alignItems: "center", gap: 4, padding: 8 } },
      h(ui.Button, { size: "sm", variant: "ghost", loading: busy, onClick: read }, sdk.t("pulls.more")),
      error ? h("span", { style: { color: "var(--df-danger)", fontSize: 12 } }, error) : null,
    );
  }

  /** `items` and those of `next` that are not among them, told apart by `number`. */
  const withPage = (items, next) => [...items, ...next.filter((item) => !items.some((known) => known.number === item.number))];

  return { More, withPage, failure, formatDate, keyOf, centered, muted, toolbar, prose, SignIn, Conversation };
}
