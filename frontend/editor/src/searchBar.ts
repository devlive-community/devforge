// The bar above the text that finds and replaces in the file: what is typed is found at once,
// with how many places there are and which one is selected.

import {
  SearchQuery,
  closeSearchPanel,
  findNext,
  findPrevious,
  getSearchQuery,
  gotoLine,
  openSearchPanel,
  replaceAll,
  replaceNext,
  search,
  searchPanelOpen,
  selectMatches,
  setSearchQuery,
} from "@codemirror/search";
import { EditorState, type Extension, StateEffect } from "@codemirror/state";
import { EditorView, type Panel, type ViewUpdate, runScopeHandlers } from "@codemirror/view";

/** The words of the bar, and of the field that goes to a line. */
export interface SearchTexts {
  find: string;
  replace: string;
  matchCase: string;
  words: string;
  regexp: string;
  previous: string;
  next: string;
  /** Selects every place. */
  selectAll: string;
  replaceOne: string;
  replaceAll: string;
  toggleReplace: string;
  close: string;
  none: string;
  invalid: string;
  /** Which place is selected (0 for none of them) of how many; `more` when there are more. */
  count(at: number, of: number, more: boolean): string;
  gotoLine: string;
  go: string;
}

/** The most places counted, and the longest text searched while typing. */
const COUNTED = 1000;
const LONGEST = 5_000_000;
/** How long after a change the places are counted again. */
const COUNTED_AFTER = 80;

const ICONS = {
  previous: "M8 13V3.5M3.5 8 8 3.5 12.5 8",
  next: "M8 3v9.5M3.5 8 8 12.5 12.5 8",
  selectAll: "M2.5 4h11M2.5 8h11M2.5 12h11",
  close: "M4 4l8 8M12 4l-8 8",
  toggle: "M6 3.5 10.5 8 6 12.5",
};

/** Shows the field to replace with, for the bar of the editor. */
const showReplace = StateEffect.define<boolean>();

/** The places `query` finds, up to `COUNTED`, and whether there are more. */
export function placesOf(state: EditorState, query: SearchQuery): { places: { from: number; to: number }[]; more: boolean } {
  const places: { from: number; to: number }[] = [];
  if (!query.valid || state.doc.length > LONGEST) return { places, more: false };
  const cursor = query.getCursor(state);
  for (let next = cursor.next(); !next.done; next = cursor.next()) {
    if (places.length === COUNTED) return { places, more: true };
    places.push({ from: next.value.from, to: next.value.to });
  }
  return { places, more: false };
}

class SearchBar implements Panel {
  readonly dom = document.createElement("div");
  readonly top = true;
  private readonly view: EditorView;
  private readonly texts: SearchTexts;
  private readonly find: HTMLInputElement;
  private readonly replace: HTMLInputElement;
  private readonly count = document.createElement("span");
  private readonly second = document.createElement("div");
  private readonly toggles: Record<"caseSensitive" | "wholeWord" | "regexp", HTMLButtonElement>;
  private readonly unfold: HTMLButtonElement;
  private readonly needing: HTMLButtonElement[] = [];
  /** Where the user was when what is typed began: the first place found is from there on. */
  private origin: number;
  private found: ReturnType<typeof placesOf> = { places: [], more: false };
  private timer: ReturnType<typeof setTimeout> | undefined;

  constructor(view: EditorView, texts: SearchTexts) {
    this.view = view;
    this.texts = texts;
    this.origin = view.state.selection.main.from;
    this.dom.className = "cm-search cm-df-search";
    this.dom.setAttribute("role", "search");
    this.dom.setAttribute("aria-label", texts.find);
    this.dom.addEventListener("keydown", (event) => this.key(event));

    this.find = this.field("search", texts.find);
    this.find.setAttribute("main-field", "true");
    this.replace = this.field("replace", texts.replace);
    this.toggles = {
      caseSensitive: this.toggle("case", "Aa", texts.matchCase),
      wholeWord: this.toggle("word", "W", texts.words),
      regexp: this.toggle("re", ".*", texts.regexp),
    };
    this.count.className = "cm-df-search-count";
    this.count.setAttribute("role", "status");
    this.unfold = this.icon("toggle", texts.toggleReplace, () => this.showReplace(this.second.hidden === true));
    this.unfold.setAttribute("aria-expanded", "false");

    const box = document.createElement("div");
    box.className = "cm-df-search-box";
    box.append(this.find, ...Object.values(this.toggles));
    const first = document.createElement("div");
    first.className = "cm-df-search-row";
    const steps = [
      this.icon("previous", texts.previous, () => findPrevious(view)),
      this.icon("next", texts.next, () => findNext(view)),
      this.icon("selectAll", texts.selectAll, () => this.selectAll()),
    ];
    this.needing.push(...steps);
    const readOnly = view.state.readOnly;
    if (!readOnly) first.append(this.unfold);
    first.append(box, this.count, ...steps, this.icon("close", texts.close, () => closeSearchPanel(view)));

    const with_ = document.createElement("div");
    with_.className = "cm-df-search-box";
    with_.append(this.replace);
    this.second.className = "cm-df-search-row cm-df-search-second";
    this.second.hidden = true;
    const changes = [
      this.button("cm-df-search-text", texts.replaceOne, () => replaceNext(view)),
      this.button("cm-df-search-text", texts.replaceAll, () => replaceAll(view)),
    ];
    changes[0]!.textContent = texts.replaceOne;
    changes[1]!.textContent = texts.replaceAll;
    this.needing.push(...changes);
    this.second.append(with_, ...changes);
    this.dom.append(first, ...(readOnly ? [] : [this.second]));
    this.show(getSearchQuery(view.state));
    this.recount();
  }

  private field(name: string, label: string): HTMLInputElement {
    const field = document.createElement("input");
    field.name = name;
    field.placeholder = label;
    field.setAttribute("aria-label", label);
    field.autocomplete = "off";
    field.spellcheck = false;
    field.addEventListener("input", () => this.commit(name === "search"));
    return field;
  }

  private button(className: string, label: string, act: () => void): HTMLButtonElement {
    const button = document.createElement("button");
    button.type = "button";
    button.className = className;
    button.title = label;
    button.setAttribute("aria-label", label);
    // The field keeps the focus.
    button.addEventListener("mousedown", (event) => event.preventDefault());
    button.addEventListener("click", act);
    return button;
  }

  private icon(icon: keyof typeof ICONS, label: string, act: () => void): HTMLButtonElement {
    const button = this.button("cm-df-search-icon", label, act);
    button.name = icon;
    button.innerHTML = `<svg width="14" height="14" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="${ICONS[icon]}"/></svg>`;
    return button;
  }

  private toggle(name: string, sign: string, label: string): HTMLButtonElement {
    const button = this.button("cm-df-search-toggle", label, () => {
      button.setAttribute("aria-pressed", String(button.getAttribute("aria-pressed") !== "true"));
      this.commit(true);
    });
    button.name = name;
    button.textContent = sign;
    button.setAttribute("aria-pressed", "false");
    return button;
  }

  private on(name: keyof SearchBar["toggles"]): boolean {
    return this.toggles[name].getAttribute("aria-pressed") === "true";
  }

  /** Takes over what the bar says; with `go`, the first place from where the user was is shown. */
  private commit(go: boolean): void {
    const query = new SearchQuery({
      search: this.find.value,
      replace: this.replace.value,
      caseSensitive: this.on("caseSensitive"),
      wholeWord: this.on("wholeWord"),
      regexp: this.on("regexp"),
      literal: !this.on("regexp"),
    });
    const { view } = this;
    if (query.eq(getSearchQuery(view.state))) return;
    const effects: StateEffect<unknown>[] = [setSearchQuery.of(query)];
    if (!go || !query.valid || view.state.doc.length > LONGEST) return view.dispatch({ effects });
    const after = query.getCursor(view.state, this.origin).next();
    const first = after.done ? query.getCursor(view.state).next() : after;
    if (first.done) return view.dispatch({ effects });
    const { from, to } = first.value;
    effects.push(EditorView.scrollIntoView(from, { y: "center" }));
    view.dispatch({ effects, selection: { anchor: from, head: to }, userEvent: "select.search" });
  }

  private selectAll(): void {
    if (selectMatches(this.view)) this.view.focus();
  }

  private key(event: KeyboardEvent): void {
    if (event.isComposing) return;
    const { view } = this;
    if (runScopeHandlers(view, event, "search-panel")) {
      event.preventDefault();
      return;
    }
    const inField = event.target === this.find || event.target === this.replace;
    if (event.key !== "Enter" || !inField) return;
    event.preventDefault();
    if (event.target === this.replace) (event.metaKey || event.ctrlKey ? replaceAll : replaceNext)(view);
    else if (event.altKey) this.selectAll();
    else (event.shiftKey ? findPrevious : findNext)(view);
  }

  private showReplace(shown: boolean): void {
    if (this.view.state.readOnly) return;
    this.second.hidden = !shown;
    this.unfold.setAttribute("aria-expanded", String(shown));
    (shown && this.find.value ? this.replace : this.find).focus();
  }

  /** Shows `query`, as something else than the bar set it. */
  private show(query: SearchQuery): void {
    if (this.find.value !== query.search) this.find.value = query.search;
    if (this.replace.value !== query.replace) this.replace.value = query.replace;
    for (const name of ["caseSensitive", "wholeWord", "regexp"] as const) {
      this.toggles[name].setAttribute("aria-pressed", String(query[name]));
    }
  }

  private recount(): void {
    clearTimeout(this.timer);
    this.timer = undefined;
    this.found = placesOf(this.view.state, getSearchQuery(this.view.state));
    this.tell();
  }

  /** Says how many places there are and which one is selected. */
  private tell(): void {
    const { state } = this.view;
    const query = getSearchQuery(state);
    const { places, more } = this.found;
    const wrong = query.search !== "" && !query.valid;
    const long = state.doc.length > LONGEST;
    const { from, to } = state.selection.main;
    const at = places.findIndex((place) => place.from === from && place.to === to) + 1;
    const text = !query.search || (long && !wrong)
      ? ""
      : wrong
        ? this.texts.invalid
        : places.length === 0
          ? this.texts.none
          : this.texts.count(at, places.length, more);
    if (this.count.textContent !== text) this.count.textContent = text;
    const nothing = wrong || (query.search !== "" && !long && places.length === 0);
    this.dom.classList.toggle("cm-df-search-nothing", nothing);
    this.find.setAttribute("aria-invalid", String(nothing));
    for (const button of this.needing) button.disabled = nothing || !query.search;
  }

  mount(): void {
    this.find.select();
  }

  update(update: ViewUpdate): void {
    let asked = false;
    for (const transaction of update.transactions) {
      for (const effect of transaction.effects) {
        if (effect.is(setSearchQuery)) {
          asked = true;
          if (!effect.value.eq(getSearchQuery(update.startState))) this.show(effect.value);
        } else if (effect.is(showReplace)) this.showReplace(effect.value);
      }
      if (transaction.docChanged) this.origin = transaction.changes.mapPos(this.origin);
      // The user went on to another place, by the arrows or in the text.
      if (transaction.selection && !(transaction.isUserEvent("select.search") && transaction.effects.some((e) => e.is(setSearchQuery)))) {
        this.origin = transaction.newSelection.main.from;
      }
    }
    if (asked || update.docChanged) {
      this.timer ??= setTimeout(() => this.recount(), COUNTED_AFTER);
    } else if (update.selectionSet) this.tell();
  }

  destroy(): void {
    clearTimeout(this.timer);
  }
}

/** The bar, instead of the library's own panel. */
export function searchBar(texts: SearchTexts): Extension {
  return [
    search({ top: true, createPanel: (view) => new SearchBar(view, texts) }),
    EditorState.phrases.of({ "Go to line": texts.gotoLine, go: texts.go, close: texts.close }),
    theme,
  ];
}

const COMMANDS: Record<string, (view: EditorView) => boolean> = {
  find: openSearchPanel,
  replace(view) {
    if (!searchPanelOpen(view.state)) openSearchPanel(view);
    view.dispatch({ effects: showReplace.of(true) });
    return true;
  },
  findNext,
  findPrevious,
  gotoLine,
};

/** Runs one of the commands of the bar; `null` when `command` is none. */
export function runSearchCommand(view: EditorView, command: string): boolean | null {
  return COMMANDS[command]?.(view) ?? null;
}

const theme = EditorView.theme({
  ".cm-panels": { fontFamily: "var(--font-sans)", fontSize: "12px", zIndex: "20" },
  ".cm-panels.cm-panels-top": { borderBottom: "1px solid var(--df-border)" },
  ".cm-panel.cm-df-search": { padding: "4px 8px", display: "flex", flexDirection: "column", gap: "4px" },
  ".cm-df-search-row": { display: "flex", alignItems: "center", gap: "4px", minWidth: "0" },
  ".cm-df-search-row[hidden]": { display: "none" },
  ".cm-df-search-second": { paddingLeft: "28px" },
  ".cm-df-search-box": {
    display: "flex",
    alignItems: "center",
    gap: "2px",
    flex: "0 1 340px",
    minWidth: "120px",
    height: "26px",
    padding: "0 3px 0 8px",
    boxSizing: "border-box",
    backgroundColor: "var(--df-surface)",
    border: "1px solid var(--df-border)",
    borderRadius: "5px",
  },
  ".cm-df-search-box:focus-within": { borderColor: "var(--df-primary)" },
  ".cm-df-search-nothing .cm-df-search-box:has([name=search])": { borderColor: "var(--df-danger)" },
  ".cm-panel.cm-df-search input": {
    flex: "1 1 0",
    minWidth: "0",
    margin: "0",
    padding: "0",
    border: "none",
    outline: "none",
    background: "transparent",
    color: "var(--df-fg)",
    fontFamily: "var(--font-mono)",
    fontSize: "12px",
  },
  ".cm-df-search input::placeholder": { color: "var(--df-fg-subtle)", fontFamily: "var(--font-sans)" },
  ".cm-panel.cm-df-search button": {
    display: "inline-flex",
    alignItems: "center",
    justifyContent: "center",
    flex: "none",
    margin: "0",
    height: "22px",
    minWidth: "22px",
    padding: "0 4px",
    boxSizing: "border-box",
    border: "1px solid transparent",
    borderRadius: "4px",
    background: "transparent",
    color: "var(--df-fg-muted)",
    fontFamily: "var(--font-sans)",
    fontSize: "11px",
    cursor: "pointer",
  },
  ".cm-panel.cm-df-search button:hover:not(:disabled)": { backgroundColor: "var(--df-hover)", color: "var(--df-fg)" },
  ".cm-panel.cm-df-search button:focus-visible": { outline: "none", borderColor: "var(--df-primary)" },
  ".cm-panel.cm-df-search button:disabled": { color: "var(--df-fg-subtle)", cursor: "default" },
  ".cm-panel.cm-df-search button[aria-pressed=true]": { backgroundColor: "var(--df-primary-soft)", color: "var(--df-primary)" },
  ".cm-panel.cm-df-search button.cm-df-search-text": { height: "26px", padding: "0 10px", fontSize: "12px", borderColor: "var(--df-border)", color: "var(--df-fg)" },
  ".cm-panel.cm-df-search button.cm-df-search-text:disabled": { color: "var(--df-fg-subtle)" },
  ".cm-panel.cm-df-search button[name=close]": { position: "static", marginLeft: "auto" },
  ".cm-df-search [name=toggle][aria-expanded=true] svg": { transform: "rotate(90deg)" },
  ".cm-df-search-count": { minWidth: "72px", padding: "0 6px", color: "var(--df-fg-muted)", whiteSpace: "nowrap" },
  ".cm-df-search-nothing .cm-df-search-count": { color: "var(--df-danger)" },
  ".cm-searchMatch.cm-searchMatch-selected": { backgroundColor: "var(--df-primary-soft)", outline: "1px solid var(--df-primary)" },
  // The library's field for a line's number.
  ".cm-dialog.cm-goto-line": { padding: "6px 8px", display: "flex", alignItems: "center" },
  ".cm-dialog.cm-goto-line label": { fontSize: "12px" },
  ".cm-goto-line .cm-textfield": {
    height: "26px",
    padding: "0 8px",
    boxSizing: "border-box",
    backgroundColor: "var(--df-surface)",
    border: "1px solid var(--df-border)",
    borderRadius: "5px",
    color: "var(--df-fg)",
    outline: "none",
    fontSize: "12px",
  },
  ".cm-goto-line .cm-textfield:focus": { borderColor: "var(--df-primary)" },
  ".cm-goto-line .cm-button": {
    height: "26px",
    padding: "0 10px",
    backgroundImage: "none",
    backgroundColor: "transparent",
    border: "1px solid var(--df-border)",
    borderRadius: "4px",
    color: "var(--df-fg)",
    fontSize: "12px",
    cursor: "pointer",
  },
  ".cm-goto-line .cm-button:hover": { backgroundColor: "var(--df-hover)" },
  ".cm-goto-line .cm-dialog-close": { color: "var(--df-fg-muted)", cursor: "pointer" },
});
