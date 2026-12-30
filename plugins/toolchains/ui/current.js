// The SDK in use, in the status bar: that of the language of the file the user works in, else of
// the project. A click lists the others there are, to choose one for the project.
//
// It asks the plugin's code (backend/src/lib.rs): `toolchains/kinds`, `toolchains/status {kind}`,
// `toolchains/choose {kind, id}`, and `toolchains/detect {kind}` once for a kind of the project of
// which none is known; and looks again on `toolchains.changed` and when the window gets the focus.
import { displayName } from "./toolchains.js";

/** @typedef {import("@devforge/plugin-ui").PluginUiSdk} PluginUiSdk */
/** @typedef {import("./toolchains.js").Entry} Entry */
/**
 * @typedef {{ kind: string, product: string, files: string[], own: boolean }} Kind
 * @typedef {{ id: string | null, version: string, reason: "chosen" | "project" | "found" | "default" }} Used
 * @typedef {{ used: Used | null, toolchains: Entry[] }} Status
 */

/**
 * The kinds a file is of: `*.py` names every file that ends like that, anything else one file.
 * @param {Kind[]} kinds
 * @param {string | null} path
 */
export function kindsOf(kinds, path) {
  const name = path?.split(/[\\/]/).pop();
  if (!name) return [];
  return kinds.filter((kind) => kind.files.some((file) => (file.startsWith("*") ? name.endsWith(file.slice(1)) : name === file)));
}

/**
 * The kind to show: that of the file, else the one shown before, else the project's first; none
 * when the project has to do with none.
 * @param {Kind[]} kinds
 * @param {string | null} path
 * @param {string | null} before
 */
export function shownKind(kinds, path, before) {
  const own = kinds.filter((kind) => kind.own);
  return kindsOf(kinds, path)[0] ?? own.find((kind) => kind.kind === before) ?? own[0] ?? null;
}

/** @param {PluginUiSdk} sdk */
export default function define(sdk) {
  const { React, t, backend } = sdk;
  const ui = /** @type {Record<string, any>} */ (sdk.ui);
  const h = React.createElement;

  const report = (/** @type {unknown} */ reason) => {
    const error = /** @type {{ code?: string, params?: Record<string, unknown> } | null} */ (reason);
    const code = error?.code ?? "unknown";
    const said = t(`error.${code}`, error?.params ?? {});
    ui["toast"]({ title: said === `error.${code}` ? t("error.unknown", { code }) : said, tone: "danger" });
  };

  /** Kinds looked for because none was known, in this window: whether that is over. @type {Map<string, boolean>} */
  const looked = new Map();

  const muted = { color: "var(--df-fg-muted)", fontSize: 12 };
  const cut = { overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" };
  // As in other popups the row under the pointer takes the focus: one is highlighted at a time.
  const focusOnHover = (/** @type {{ currentTarget: HTMLElement }} */ event) => event.currentTarget.focus();

  return function CurrentSdk() {
    const [kinds, setKinds] = React.useState(/** @type {Kind[]} */ ([]));
    const [file, setFile] = React.useState(() => sdk.activeFile());
    const [shown, setShown] = React.useState(/** @type {string | null} */ (null));
    const [known, setKnown] = React.useState(/** @type {Record<string, Status>} */ ({}));
    const [open, setOpen] = React.useState(false);

    const loadKinds = React.useCallback(() => {
      backend.call("toolchains/kinds", {}).then(
        (answer) => setKinds(/** @type {{ kinds: Kind[] }} */ (answer).kinds),
        () => setKinds([]),
      );
    }, []);
    const load = React.useCallback((/** @type {string} */ kind) => {
      backend.call("toolchains/status", { kind }).then(
        (answer) => {
          const status = /** @type {Status} */ (answer);
          setKnown((before) => ({ ...before, [kind]: status }));
          if (status.toolchains.length === 0 && !looked.has(kind)) {
            looked.set(kind, false);
            const over = () => {
              looked.set(kind, true);
              load(kind);
            };
            backend.call("toolchains/detect", { kind }).then(over, over);
          }
        },
        () => {},
      );
    }, []);

    React.useEffect(() => {
      loadKinds();
      return sdk.onActiveFile(setFile);
    }, [loadKinds]);

    // A file of a language the project had none of so far makes it one of the project's.
    const current = shownKind(kinds, file, shown);
    const kind = current?.kind ?? null;
    React.useEffect(() => setShown(kind), [kind]);
    React.useEffect(() => {
      if (current && !current.own) loadKinds();
    }, [kind]);

    React.useEffect(() => {
      if (kind === null) return;
      const again = () => load(kind);
      again();
      const stop = backend.on("toolchains.changed", () => {
        loadKinds();
        again();
      });
      window.addEventListener("focus", again);
      return () => {
        stop();
        window.removeEventListener("focus", again);
      };
    }, [kind, load, loadKinds]);

    const status = kind === null ? undefined : known[kind];
    if (!current || !status) return null;

    const { used, toolchains } = status;
    const product = current.product;
    const looking = toolchains.length === 0 && looked.get(current.kind) === false;
    const missing = !used && !looking && toolchains.length === 0;
    // What it is, and why; without a choice, a wish or a default it is left to the language.
    const [name, why] = used
      ? [`${product} ${used.version}`, t(`current.reason.${used.reason}`, { name: `${product} ${used.version}` })]
      : looking
        ? [`${product} …`, t("current.looking", { product })]
        : missing
          ? [t("current.none", { product }), t("current.missing", { product })]
          : [t("current.unset", { product }), t("current.reason.unset", { product })];
    const choices = kinds.filter((each) => each.own || each === current);
    const chosen = used?.reason === "chosen" ? used.id : null;

    /** @param {string | null} id @param {string} what */
    const choose = (id, what) => {
      setOpen(false);
      backend.call("toolchains/choose", { kind, id }).then(() => {
        load(current.kind);
        ui["toast"]({ title: id === null ? t("current.automaticNow", { product }) : t("current.chosen", { name: `${product} ${what}` }), tone: "success" });
      }, report);
    };

    /** @param {string} key @param {string} label @param {string | null} detail @param {boolean} on @param {() => void} pick @param {string} [title] */
    const row = (key, label, detail, on, pick, title) =>
      h(
        "button",
        { key, type: "button", role: "menuitemradio", "aria-checked": on, title, className: ui["popupItem"], style: { width: "100%" }, onMouseEnter: focusOnHover, onClick: pick },
        h("span", { "aria-hidden": true, style: { width: 14, flexShrink: 0, textAlign: "center" } }, on ? "✓" : ""),
        h("span", { style: { ...cut, flexShrink: 0, maxWidth: "55%", fontWeight: on ? 600 : 400 } }, label),
        detail && h("span", { className: ui["popupMuted"], style: { ...cut, marginLeft: "auto", paddingLeft: 12, minWidth: 0, fontSize: 11 } }, detail),
      );

    const content = h(
      "div",
      { style: { width: 440, padding: 4, fontSize: 13 } },
      choices.length > 1 &&
        h(
          "div",
          { style: { padding: 4 } },
          h(ui["Select"], {
            size: "sm",
            value: current.kind,
            // A file open shows its own language again once another file is worked in.
            onValueChange: (/** @type {string} */ next) => {
              setFile(null);
              setShown(next);
            },
            options: choices.map((each) => ({ value: each.kind, label: each.product })),
            "aria-label": t("current.language"),
          }),
        ),
      h("div", { style: { ...muted, padding: "4px 8px" } }, why),
      h(
        "div",
        { role: "menu", "aria-label": t("project.uses"), style: { maxHeight: 280, overflow: "auto" } },
        row("automatic", t("current.automatic"), null, chosen === null, () => (chosen === null ? setOpen(false) : choose(null, ""))),
        toolchains
          .filter((entry) => !entry.missing)
          .map((entry) => row(entry.id, displayName(entry), entry.home, entry.id === chosen, () => (entry.id === chosen ? setOpen(false) : choose(entry.id, entry.version)), `${displayName(entry)} · ${entry.arch}\n${entry.home}`)),
      ),
      h("div", { className: ui["popupSeparator"] }),
      h(
        "button",
        {
          type: "button",
          className: ui["popupItem"],
          style: { width: "100%" },
          onMouseEnter: focusOnHover,
          onClick: () => {
            setOpen(false);
            sdk.openSettings?.("toolchains", current.kind);
          },
        },
        h("span", { style: { width: 14, flexShrink: 0 } }),
        t("current.manage"),
      ),
    );

    return h(
      ui["Popover"],
      { open, onOpenChange: setOpen, label: t("current.title"), placement: "top-end", content },
      h(
        "button",
        {
          type: "button",
          title: why,
          style: { ...cut, padding: "1px 6px", background: "transparent", border: 0, font: "inherit", color: missing ? "var(--df-warning)" : "var(--df-fg-muted)", cursor: "default", maxWidth: 220 },
        },
        name,
      ),
    );
  };
}
