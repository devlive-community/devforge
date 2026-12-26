// Reviewing a pull request in its window: the files with what changed in them and the comments on
// their lines, saying what one thinks of the whole, and merging.
//
// It asks the plugin's code (backend/src/lib.rs): `lineComment {.., refs, place, body}`,
// `reply {.., thread, body}`, `verdict {.., verdict, head, body}` and `merge {.., method, head}`.

export function defineReview(sdk, shared) {
  const { React, ui } = sdk;
  const h = React.createElement;
  const { useState } = React;
  const { failure, formatDate, muted, prose } = shared;

  const STATUS_TONE = { added: "success", deleted: "danger", renamed: "warning", modified: "neutral" };
  const BACKGROUND = {
    added: "color-mix(in srgb, var(--df-success) 14%, transparent)",
    deleted: "color-mix(in srgb, var(--df-danger) 14%, transparent)",
    hunk: "var(--df-surface)",
  };
  const SIGN = { added: "+", deleted: "−", same: " ", hunk: "" };
  const danger = { color: "var(--df-danger)", fontSize: 12 };
  const target = (repository, number) => ({ root: repository.root, remote: repository.remote, number });

  /** A box for a comment, sent with `send`, which resolves once it is there. */
  function Box({ label, sendLabel, send, onCancel }) {
    const [text, setText] = useState("");
    const [busy, setBusy] = useState(false);
    const [problem, setProblem] = useState(null);
    const post = async () => {
      if (busy || !text.trim()) return;
      setBusy(true);
      setProblem(null);
      try {
        await send(text);
      } catch (e) {
        setProblem(failure(e));
        setBusy(false);
      }
    };
    return h(
      "div",
      { style: { display: "flex", flexDirection: "column", gap: 6, padding: "6px 0" } },
      h(ui.Textarea, {
        value: text,
        onValueChange: setText,
        rows: 3,
        autoFocus: true,
        placeholder: label,
        "aria-label": label,
        disabled: busy,
        onKeyDown: (event) => {
          if (event.key === "Enter" && (event.metaKey || event.ctrlKey)) {
            event.preventDefault();
            void post();
          }
        },
      }),
      h(
        "div",
        { style: { display: "flex", alignItems: "center", gap: 8 } },
        h(ui.Button, { size: "sm", variant: "primary", loading: busy, disabled: !text.trim(), onClick: post }, sendLabel),
        h(ui.Button, { size: "sm", variant: "ghost", disabled: busy, onClick: onCancel }, sdk.t("pulls.cancel")),
        problem ? h("span", { style: danger }, problem) : null,
      ),
    );
  }

  /** The comments on one line. */
  function Thread({ thread, repository, number, onReply }) {
    const [answering, setAnswering] = useState(false);
    const send = async (body) => {
      const comment = await sdk.backend.call("reply", { ...target(repository, number), thread: thread.id, body });
      setAnswering(false);
      onReply(thread, comment);
    };
    return h(
      "div",
      { role: "group", "aria-label": sdk.t("pulls.thread"), style: { margin: "4px 12px 4px 90px", padding: "6px 10px", border: "1px solid var(--df-border)", borderRadius: 6, background: "var(--df-surface)", fontFamily: "var(--font-sans)" } },
      thread.resolved || thread.line === null
        ? h("div", { style: { display: "flex", gap: 6, marginBottom: 4 } }, thread.resolved ? h(ui.Badge, { tone: "success" }, sdk.t("pulls.resolved")) : null, thread.line === null ? h(ui.Badge, null, sdk.t("pulls.outdated")) : null)
        : null,
      thread.comments.map((comment, index) =>
        h(
          "div",
          { key: index, style: { padding: "2px 0 6px" } },
          h("div", { style: muted }, h("strong", { style: { color: "var(--df-fg)" } }, comment.author), " · ", formatDate(comment.created)),
          h("p", { style: prose }, comment.body),
        ),
      ),
      !repository.signedIn || !thread.id
        ? null
        : answering
          ? h(Box, { label: sdk.t("pulls.replyText"), sendLabel: sdk.t("pulls.reply"), send, onCancel: () => setAnswering(false) })
          : h(ui.Button, { size: "sm", variant: "ghost", onClick: () => setAnswering(true) }, sdk.t("pulls.reply")),
    );
  }

  /** Whether `thread` is about `row`. */
  function belongs(thread, row) {
    if (row.kind === "hunk") return false;
    if (thread.line !== null) return thread.old ? row.kind === "deleted" && row.old === thread.line : row.new === thread.line;
    return thread.position !== null && thread.position === row.position;
  }

  function Changes({ file, threads, repository, number, refs, onThread, onReply }) {
    const [writing, setWriting] = useState(null);
    const [over, setOver] = useState(null);
    const rows = file.rows || [];
    const placed = new Set();
    const draw = (thread) => h(Thread, { key: `${thread.id}:${thread.path}:${thread.comments[0] && thread.comments[0].created}:${threads.indexOf(thread)}`, thread, repository, number, onReply });
    const cell = { width: 40, flexShrink: 0, textAlign: "right", paddingRight: 6, color: "var(--df-fg-subtle)", userSelect: "none" };
    const lines = rows.map((row, index) => {
      const here = threads.filter((thread) => !placed.has(thread) && belongs(thread, row));
      for (const thread of here) placed.add(thread);
      const line = row.new === null ? row.old : row.new;
      const send = async (body) => {
        const place = { path: file.path, previous: file.previous || null, old: row.old, new: row.new, position: row.position };
        const thread = await sdk.backend.call("lineComment", { ...target(repository, number), refs, place, body });
        setWriting(null);
        onThread(thread);
      };
      return h(
        React.Fragment,
        { key: index },
        h(
          "div",
          { onMouseEnter: () => setOver(index), onMouseLeave: () => setOver(null), style: { position: "relative", display: "flex", background: BACKGROUND[row.kind], color: row.kind === "hunk" ? "var(--df-fg-muted)" : undefined } },
          h("span", { style: cell }, row.old === null ? "" : row.old),
          h("span", { style: cell }, row.new === null ? "" : row.new),
          // Over the numbers, so that nothing moves when it shows.
          repository.signedIn && row.kind !== "hunk"
            ? h(
                "button",
                {
                  type: "button",
                  "aria-label": sdk.t("pulls.commentOn", { line }),
                  title: sdk.t("pulls.commentOn", { line }),
                  onClick: () => setWriting(index),
                  onFocus: () => setOver(index),
                  style: { position: "absolute", left: 2, top: 1, width: 16, height: 16, lineHeight: "14px", padding: 0, border: 0, borderRadius: 4, background: "var(--df-primary)", color: "var(--df-fg-on-primary)", cursor: "default", opacity: over === index ? 1 : 0 },
                },
                "+",
              )
            : null,
          h("span", { style: { width: 14, flexShrink: 0, textAlign: "center", userSelect: "none" } }, SIGN[row.kind]),
          h("span", { style: { whiteSpace: "pre-wrap", overflowWrap: "anywhere", flex: 1, minWidth: 0 } }, row.text),
        ),
        here.map(draw),
        writing === index
          ? h("div", { style: { margin: "0 12px 0 90px", fontFamily: "var(--font-sans)" } }, h(Box, { label: sdk.t("pulls.lineComment", { line }), sendLabel: sdk.t("pulls.post"), send, onCancel: () => setWriting(null) }))
          : null,
      );
    });
    const rest = threads.filter((thread) => !placed.has(thread));
    return h(
      "div",
      { style: { borderBottom: "1px solid var(--df-border)", fontFamily: "var(--font-mono)", fontSize: 12, lineHeight: "18px" } },
      rest.map(draw),
      rows.length ? lines : h("div", { style: { ...muted, padding: "6px 12px" } }, sdk.t("pulls.noPatch")),
    );
  }

  /** The files; a click shows what changed in one. */
  function Files({ files, error, review, repository, number, refs, onThread, onReply }) {
    const [open, setOpen] = useState(() => new Set());
    if (error) return h(ui.Empty, { title: failure(error) });
    if (!files.length) return h(ui.Empty, { title: sdk.t("pulls.noFiles") });
    const all = (review && review.threads) || [];
    const toggle = (path) => {
      const next = new Set(open);
      if (!next.delete(path)) next.add(path);
      setOpen(next);
    };
    return h(
      "div",
      null,
      review && review.threadsError ? h("div", { style: { ...danger, padding: "6px 12px" } }, sdk.t("pulls.threadsFailed", { reason: failure(review.threadsError) })) : null,
      files.map((file) => {
        const threads = all.filter((thread) => thread.path === file.path || (thread.old && thread.path === file.previous));
        const shown = open.has(file.path);
        return h(
          "div",
          { key: file.path },
          h(
            "button",
            {
              type: "button",
              "aria-expanded": shown,
              onClick: () => toggle(file.path),
              style: { display: "flex", width: "100%", alignItems: "center", gap: 8, padding: "3px 12px", fontSize: 12, border: 0, font: "inherit", color: "inherit", background: "transparent", textAlign: "left", cursor: "default" },
            },
            h("span", { "aria-hidden": true, style: { width: 10, color: "var(--df-fg-subtle)" } }, shown ? "▾" : "▸"),
            h(ui.Badge, { tone: STATUS_TONE[file.status] || "neutral" }, sdk.t(`pulls.file.${file.status}`)),
            h("span", { style: { flex: 1, minWidth: 0, overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap", fontSize: 12 }, title: file.path }, file.path, file.previous ? h("span", { style: muted }, " ", sdk.t("pulls.renamedFrom", { path: file.previous })) : null),
            threads.length ? h("span", { style: muted }, sdk.t("pulls.threads", { count: threads.length })) : null,
            h("span", { style: { color: "var(--df-success)", fontVariantNumeric: "tabular-nums", fontSize: 12 } }, `+${file.additions}`),
            h("span", { style: { color: "var(--df-danger)", fontVariantNumeric: "tabular-nums", fontSize: 12 } }, `−${file.deletions}`),
          ),
          shown ? h(Changes, { file, threads, repository, number, refs, onThread, onReply }) : null,
        );
      }),
    );
  }

  /** A dialog that sends one thing and closes once the service took it. */
  function Ask({ title, confirm, confirmTone, disabled, send, onClose, children }) {
    const [busy, setBusy] = useState(false);
    const [problem, setProblem] = useState(null);
    const go = async () => {
      setBusy(true);
      setProblem(null);
      try {
        await send();
        onClose();
      } catch (e) {
        setProblem(failure(e));
        setBusy(false);
      }
    };
    return h(
      ui.Modal,
      {
        open: true,
        onOpenChange: (next) => !busy && !next && onClose(),
        title,
        closeLabel: sdk.t("pulls.close"),
        size: "sm",
        busy,
        footer: h(
          React.Fragment,
          null,
          h(ui.Button, { disabled: busy, onClick: onClose }, sdk.t("pulls.cancel")),
          h(ui.Button, { variant: confirmTone, loading: busy, disabled, onClick: go }, confirm),
        ),
      },
      h("div", { style: { display: "flex", flexDirection: "column", gap: 10, height: 190, overflow: "auto", fontSize: 13 } }, children, problem ? h("div", { role: "alert", style: danger }, problem) : null),
    );
  }

  function Verdict({ repository, pull, refs, abilities, onDone, onClose }) {
    const [verdict, setVerdict] = useState("approve");
    const [body, setBody] = useState("");
    const send = async () => {
      await sdk.backend.call("verdict", { ...target(repository, pull.number), verdict, head: refs.head, body });
      onDone(sdk.t(verdict === "approve" ? "pulls.approved" : "pulls.changesRequested"));
    };
    return h(
      Ask,
      {
        title: sdk.t("pulls.reviewTitle", { number: pull.number }),
        confirm: sdk.t("pulls.sendReview"),
        confirmTone: "primary",
        // The service wants to be told what should change.
        disabled: verdict === "requestChanges" && !body.trim(),
        send,
        onClose,
      },
      h(ui.Select, {
        value: verdict,
        onValueChange: setVerdict,
        "aria-label": sdk.t("pulls.verdict"),
        options: ["approve", ...(abilities.requestChanges ? ["requestChanges"] : [])].map((value) => ({ value, label: sdk.t(`pulls.verdict.${value}`) })),
      }),
      h(ui.Textarea, { value: body, onValueChange: setBody, rows: 4, placeholder: sdk.t("pulls.reviewText"), "aria-label": sdk.t("pulls.reviewText") }),
    );
  }

  function Merge({ repository, pull, refs, abilities, opinions, onDone, onClose }) {
    const [method, setMethod] = useState(abilities.merge[0]);
    const send = async () => {
      await sdk.backend.call("merge", { ...target(repository, pull.number), method, head: refs.head });
      onDone(sdk.t("pulls.mergedInto", { target: pull.target }));
    };
    const against = (opinions || []).filter((opinion) => !opinion.approved).map((opinion) => opinion.author);
    return h(
      Ask,
      { title: sdk.t("pulls.mergeTitle", { number: pull.number, target: pull.target }), confirm: sdk.t("pulls.merge"), confirmTone: "primary", send, onClose },
      h(ui.Select, { value: method, onValueChange: setMethod, "aria-label": sdk.t("pulls.method"), options: abilities.merge.map((value) => ({ value, label: sdk.t(`pulls.method.${value}`) })) }),
      h("div", { style: muted }, sdk.t(`pulls.methodAbout.${method}`, { source: pull.source, target: pull.target })),
      against.length ? h(ui.Banner, { tone: "warning" }, sdk.t("pulls.mergeAgainst", { names: against.join(", ") })) : null,
    );
  }

  return { Files, Verdict, Merge };
}
