// The Developer Tools window: classes made from JSON, a regular expression tried on a text,
// conversions, when a cron expression runs, and what is in a JSON Web Token. The answer follows what is typed.
//
// It asks the plugin's code (backend/src/lib.rs): `classes {json, name, target}`, `regex
// {pattern, text, replacement, ignoreCase, multiLine, dotAll}`, `convert {how, text}`, `cron
// {text, dialect}` and `jwt {text}`.

export default function define(sdk) {
  const { React, ui } = sdk;
  const h = React.createElement;
  const { useEffect, useState } = React;

  const line = "1px solid var(--df-border)";
  const muted = { color: "var(--df-fg-muted)", fontSize: 12 };
  const mono = { fontFamily: "var(--font-mono)", fontSize: 12, lineHeight: "18px" };
  const column = { display: "flex", flexDirection: "column", gap: 8, padding: 8, flex: 1, minHeight: 0 };
  const row = { display: "flex", flexWrap: "wrap", alignItems: "center", gap: 8 };

  function failure(error) {
    const code = (error && error.code) || "unknown";
    const key = `error.${code}`;
    const text = sdk.t(key, (error && error.params) || {});
    return text === key ? sdk.t("error.unknown", { code }) : text;
  }

  /** The answer to `method` for `params`, asked again a moment after they change; none for null. */
  function useAnswer(method, params) {
    const [state, setState] = useState({ answer: null, error: null });
    const key = params ? JSON.stringify(params) : null;
    useEffect(() => {
      if (key === null) {
        setState({ answer: null, error: null });
        return undefined;
      }
      let live = true;
      const wait = setTimeout(() => {
        sdk.backend.call(method, JSON.parse(key)).then(
          (answer) => live && setState({ answer, error: null }),
          (failed) => live && setState({ answer: null, error: failure(failed) }),
        );
      }, 200);
      return () => {
        live = false;
        clearTimeout(wait);
      };
    }, [method, key]);
    return state;
  }

  function Copy({ text }) {
    const copy = () =>
      navigator.clipboard.writeText(text).then(
        () => ui.toast({ tone: "success", title: sdk.t("tools.copied") }),
        () => ui.toast({ tone: "danger", title: sdk.t("tools.notCopied") }),
      );
    return h(ui.Button, { size: "sm", variant: "ghost", onClick: () => void copy() }, sdk.t("tools.copy"));
  }

  const Problem = ({ text }) => h("div", { role: "alert", style: { color: "var(--df-danger)", fontSize: 12, wordBreak: "break-word" } }, text);

  /** A text that came out, with its name and a button to copy it. */
  function Result({ label, text, children }) {
    return h(
      "div",
      { style: { display: "flex", flexDirection: "column", flex: 1, minHeight: 0 } },
      h("div", { style: { ...row, justifyContent: "space-between" } }, h("span", { style: muted }, label), h(Copy, { text })),
      h(
        "pre",
        { "aria-label": label, tabIndex: 0, style: { ...mono, flex: 1, minHeight: 0, overflow: "auto", margin: 0, padding: 8, border: line, borderRadius: 6, background: "var(--df-surface)", whiteSpace: "pre-wrap", wordBreak: "break-word", userSelect: "text" } },
        children || text,
      ),
    );
  }

  const area = (label, value, onValueChange, rows) =>
    h(ui.Textarea, { value, onValueChange, rows, placeholder: label, "aria-label": label, spellCheck: false, style: { ...mono, flexShrink: 0 } });

  const TARGETS = ["java", "record", "lombok", "typescript"];

  function Classes() {
    const [json, setJson] = useState("");
    const [name, setName] = useState("Root");
    const [target, setTarget] = useState("java");
    const { answer, error } = useAnswer("classes", json.trim() ? { json, name, target } : null);
    return h(
      "div",
      { style: column },
      h(
        "div",
        { style: row },
        h("div", { style: { width: 170 } }, h(ui.Select, { size: "sm", value: target, onValueChange: setTarget, "aria-label": sdk.t("classes.target"), options: TARGETS.map((value) => ({ value, label: sdk.t(`classes.target.${value}`) })) })),
        h(ui.Input, { size: "sm", value: name, onValueChange: setName, placeholder: sdk.t("classes.name"), "aria-label": sdk.t("classes.name"), style: { width: 130 } }),
      ),
      area(sdk.t("classes.json"), json, setJson, 9),
      error ? h(Problem, { text: error }) : null,
      answer ? h(Result, { label: sdk.t("classes.code"), text: answer.text }) : null,
    );
  }

  /** The text with its matches marked. */
  function marked(text, matches) {
    const parts = [];
    let at = 0;
    matches.forEach((match, index) => {
      parts.push(text.slice(at, match.from));
      const style = { background: "var(--df-primary-soft)", color: "inherit", borderRadius: 2, boxShadow: index % 2 ? "inset 0 -1px var(--df-primary)" : "none" };
      parts.push(h("mark", { key: index, style }, text.slice(match.from, match.to)));
      at = match.to;
    });
    parts.push(text.slice(at));
    return parts;
  }

  function Regex() {
    const [pattern, setPattern] = useState("");
    const [text, setText] = useState("");
    const [flags, setFlags] = useState({ ignoreCase: false, multiLine: false, dotAll: false });
    const [replacing, setReplacing] = useState(false);
    const [replacement, setReplacement] = useState("");
    const asked = { pattern, text, ...flags, ...(replacing ? { replacement } : {}) };
    const { answer, error } = useAnswer("regex", pattern ? asked : null);
    // The marks belong to the text they were found in.
    const [shown, setShown] = useState(null);
    useEffect(() => setShown(answer ? { answer, text } : null), [answer]);
    const matches = shown ? shown.answer.matches : [];
    const groups = matches.flatMap((match, index) => match.groups.map((group, at) => ({ id: `${index}.${at}`, name: `${index + 1} · ${group.name || at + 1}`, text: group.text })));
    return h(
      "div",
      { style: { ...column, overflow: "auto" } },
      h(ui.Input, { size: "sm", value: pattern, onValueChange: setPattern, placeholder: sdk.t("regex.pattern"), "aria-label": sdk.t("regex.pattern"), spellCheck: false, style: { ...mono, flexShrink: 0 } }),
      h(
        "div",
        { style: row },
        Object.keys(flags).map((flag) => h(ui.Checkbox, { key: flag, checked: flags[flag], onCheckedChange: (on) => setFlags({ ...flags, [flag]: on }), label: sdk.t(`regex.${flag}`) })),
        h(ui.Checkbox, { checked: replacing, onCheckedChange: setReplacing, label: sdk.t("regex.replace") }),
      ),
      replacing ? h(ui.Input, { size: "sm", value: replacement, onValueChange: setReplacement, placeholder: sdk.t("regex.replacement"), "aria-label": sdk.t("regex.replacement"), spellCheck: false, style: { ...mono, flexShrink: 0 } }) : null,
      area(sdk.t("regex.text"), text, setText, 5),
      error ? h(Problem, { text: error }) : null,
      shown
        ? h(
            React.Fragment,
            null,
            h("div", { style: { ...row, justifyContent: "space-between" } }, h("code", { style: { ...mono, wordBreak: "break-all" } }, shown.answer.java), h(Copy, { text: shown.answer.java })),
            h("div", { style: { display: "flex", flexDirection: "column", minHeight: 110, flex: 1 } }, h(Result, { label: sdk.t(shown.answer.limited ? "regex.found.limited" : "regex.found", { count: matches.length }), text: matches.map((match) => match.text).join("\n") }, marked(shown.text, matches))),
            typeof shown.answer.replaced === "string" ? h("div", { style: { display: "flex", flexDirection: "column", minHeight: 90, flex: 1 } }, h(Result, { label: sdk.t("regex.replaced"), text: shown.answer.replaced })) : null,
            groups.length > 0
              ? h(
                  "div",
                  { role: "table", "aria-label": sdk.t("regex.groups"), style: { flexShrink: 0 } },
                  h("div", { style: muted }, sdk.t("regex.groups")),
                  groups.slice(0, 200).map((group) =>
                    h("div", { key: group.id, role: "row", style: { display: "flex", gap: 8, padding: "2px 0", borderBottom: line, ...mono } }, h("span", { role: "cell", style: { width: 90, flexShrink: 0, color: "var(--df-fg-muted)" } }, group.name), h("span", { role: "cell", style: { wordBreak: "break-word", color: group.text === null ? "var(--df-fg-subtle)" : undefined } }, group.text === null ? sdk.t("regex.noGroup") : group.text)),
                  ),
                )
              : null,
          )
        : null,
    );
  }

  const WAYS = ["base64-encode", "base64-decode", "url-encode", "url-decode", "json-format", "json-minify", "java-escape", "java-unescape", "time", "hash", "case", "number"];

  function Convert() {
    const [how, setHow] = useState("base64-encode");
    const [text, setText] = useState("");
    const { answer, error } = useAnswer("convert", text ? { how, text } : null);
    return h(
      "div",
      { style: column },
      h(
        "div",
        { style: row },
        h("div", { style: { width: 220 } }, h(ui.Select, { size: "sm", value: how, onValueChange: setHow, "aria-label": sdk.t("convert.how"), options: WAYS.map((value) => ({ value, label: sdk.t(`convert.${value}`) })) })),
        how === "time" ? h(ui.Button, { size: "sm", variant: "ghost", onClick: () => setText(String(Date.now())) }, sdk.t("convert.now")) : null,
      ),
      area(sdk.t(how === "time" ? "convert.input.time" : "convert.input"), text, setText, 7),
      error ? h(Problem, { text: error }) : null,
      answer && answer.rows
        ? h(
            "div",
            { role: "table", "aria-label": sdk.t("convert.result"), style: { overflow: "auto" } },
            answer.rows.map((one) =>
              h(
                "div",
                { key: one.id, role: "row", style: { display: "flex", alignItems: "center", gap: 8, padding: "2px 0", borderBottom: line } },
                h("span", { role: "cell", style: { ...muted, width: 90, flexShrink: 0 } }, sdk.t(`convert.row.${one.id}`)),
                h("span", { role: "cell", style: { ...mono, flex: 1, minWidth: 0, wordBreak: "break-all", userSelect: "text" } }, one.value),
                h(Copy, { text: one.value }),
              ),
            ),
          )
        : answer
          ? h(Result, { label: sdk.t("convert.result"), text: answer.text })
          : null,
    );
  }

  /** Rows of a name and a text. */
  const table = (label, rows) =>
    h(
      "div",
      { role: "table", "aria-label": label },
      rows.map(([id, name, value]) =>
        h(
          "div",
          { key: id, role: "row", style: { display: "flex", gap: 8, padding: "2px 0", borderBottom: line } },
          h("span", { role: "cell", style: { ...muted, width: 84, flexShrink: 0 } }, name),
          h("span", { role: "cell", style: { ...mono, flex: 1, minWidth: 0, wordBreak: "break-word", userSelect: "text" } }, value),
        ),
      ),
    );

  const DIALECTS = ["unix", "spring", "quartz"];
  const SAMPLES = { unix: "*/15 9-17 * * MON-FRI", spring: "0 0 9 * * MON-FRI", quartz: "0 0 9 ? * MON-FRI" };

  function Cron() {
    const [dialect, setDialect] = useState("unix");
    const [text, setText] = useState("");
    const { answer, error } = useAnswer("cron", text.trim() ? { text, dialect } : null);
    const day = (n) => sdk.t(`cron.weekday.${n}`);
    const takes = (field) => {
      if (field.every) return sdk.t("cron.every");
      if (!field.values) return field.text;
      return field.values.map((n) => (field.id === "weekday" ? day(n) : n)).join(", ");
    };
    return h(
      "div",
      { style: { ...column, overflow: "auto" } },
      h("div", { style: { width: 220, flexShrink: 0 } }, h(ui.Select, { size: "sm", value: dialect, onValueChange: setDialect, "aria-label": sdk.t("cron.dialect"), options: DIALECTS.map((value) => ({ value, label: sdk.t(`cron.dialect.${value}`) })) })),
      h(ui.Input, { size: "sm", value: text, onValueChange: setText, placeholder: SAMPLES[dialect], "aria-label": sdk.t("cron.text"), spellCheck: false, style: { ...mono, flexShrink: 0 } }),
      error ? h(Problem, { text: error }) : null,
      answer
        ? h(
            React.Fragment,
            null,
            table(sdk.t("cron.fields"), answer.fields.map((field) => [field.id, sdk.t(`cron.field.${field.id}`), takes(field)])),
            answer.either ? h("div", { style: muted }, sdk.t("cron.either")) : null,
            h("div", { style: { ...muted, marginTop: 4 } }, sdk.t(answer.next.length > 0 ? "cron.next" : "cron.never")),
            answer.next.length > 0 ? table(sdk.t("cron.next"), answer.next.map((run) => [run.at, day(run.weekday), run.at])) : null,
          )
        : null,
    );
  }

  const TONES = { current: "success", expired: "danger", early: "warning", endless: "neutral", encrypted: "neutral" };

  function Jwt() {
    const [text, setText] = useState("");
    const { answer, error } = useAnswer("jwt", text.trim() ? { text } : null);
    return h(
      "div",
      { style: { ...column, overflow: "auto" } },
      area(sdk.t("jwt.text"), text, setText, 5),
      error ? h(Problem, { text: error }) : null,
      answer
        ? h(
            React.Fragment,
            null,
            h("div", { style: row }, h(ui.Badge, { tone: TONES[answer.state] }, sdk.t(`jwt.state.${answer.state}`)), answer.algorithm ? h("span", { style: mono }, answer.algorithm) : null),
            h("div", { style: muted }, sdk.t("jwt.unchecked")),
            answer.times.length > 0 ? table(sdk.t("jwt.times"), answer.times.map((time) => [time.id, sdk.t(`jwt.time.${time.id}`), time.value])) : null,
            h("div", { style: { display: "flex", flexDirection: "column", minHeight: 110, flex: 1 } }, h(Result, { label: sdk.t("jwt.header"), text: answer.header })),
            answer.payload === null ? null : h("div", { style: { display: "flex", flexDirection: "column", minHeight: 160, flex: 2 } }, h(Result, { label: sdk.t("jwt.payload"), text: answer.payload })),
          )
        : null,
    );
  }

  const TABS = { classes: Classes, regex: Regex, convert: Convert, cron: Cron, jwt: Jwt };

  return function ToolsWindow() {
    const [tab, setTab] = useState("classes");
    return h(
      "div",
      { style: { display: "flex", flexDirection: "column", height: "100%" } },
      h(ui.Tabs, { value: tab, onValueChange: setTab, "aria-label": sdk.t("toolwindow.tools"), items: Object.keys(TABS).map((value) => ({ value, label: sdk.t(`${value}.tab`) })) }),
      // All stay, with what was typed.
      Object.entries(TABS).map(([id, Tab]) => h("div", { key: id, style: { display: tab === id ? "flex" : "none", flexDirection: "column", flex: 1, minHeight: 0 } }, h(Tab))),
    );
  };
}
