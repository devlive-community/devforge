// Language services in the editor: completion, hovers and going to declarations, implementations
// and types, answered by the
// language servers the core runs for the document. The core answers about the text of a
// version it has confirmed, so a question waits until the editor's typing has reached it.

import {
  autocompletion,
  snippet,
  type Completion,
  type CompletionContext,
  type CompletionResult,
  type CompletionSource,
} from "@codemirror/autocomplete";
import { type ChangeSpec, type EditorState, type Extension, Prec, StateEffect, StateField } from "@codemirror/state";
import DOMPurify from "dompurify";
import {
  Decoration,
  type DecorationSet,
  EditorView,
  type Tooltip,
  ViewPlugin,
  hoverTooltip,
  keymap,
  showTooltip,
} from "@codemirror/view";

import { type FilePicture, fileIconTheme, fileIcons } from "./fileIcon.ts";
import { type InlayHint, inlayHints } from "./inlay.ts";
import { linkPath, renderMarkdown, renderDocumentMarkdown, renderModelMarkdown } from "./markdown.ts";
import { type SignatureHelpAnswer, signatureHelp, signatureSource } from "./signature.ts";
import type { DocumentSync } from "./sync.ts";
import { type TemplateProvider, expandTemplate, templateSource } from "./templates.ts";

/** What the document's servers can do. */
export interface LanguageInfo {
  completion: boolean;
  hover: boolean;
  definition: boolean;
  implementation: boolean;
  typeDefinition: boolean;
  references: boolean;
  typeHierarchy: boolean;
  callHierarchy: boolean;
  signatureHelp: boolean;
  /** The characters that ask for signature help as they are typed. */
  signatureTriggers: string[];
  inlayHints: boolean;
  triggerCharacters: string[];
}

export const NO_LANGUAGE: LanguageInfo = {
  completion: false,
  hover: false,
  definition: false,
  implementation: false,
  typeDefinition: false,
  references: false,
  typeHierarchy: false,
  callHierarchy: false,
  signatureHelp: false,
  signatureTriggers: [],
  inlayHints: false,
  triggerCharacters: [],
};

/**
 * What a jump looks for: the declaration of a name, what implements it, its type's declaration,
 * or where it is used.
 */
export type PlaceKind = "definition" | "implementation" | "typeDefinition" | "references";

/** The hierarchies: of a type's supertypes and subtypes, of a method's callers and callees. */
export type HierarchyKind = "type" | "call";

/** What is under an item of a hierarchy: `supertypes` or `subtypes`, `incoming` or `outgoing` calls. */
export type HierarchyDirection = "supertypes" | "subtypes" | "incoming" | "outgoing";

/** One node of a hierarchy, as the provider that answered it gave it. */
export interface HierarchyItem {
  name: string;
  /** A symbol kind by name: `class`, `interface`, `method`… */
  kind: string;
  detail?: string;
  /** Its name where it is declared, when the file is known. */
  target?: Target;
  /** For a caller or a callee: the calls that make it one. */
  calls?: Target[];
  /** What answered, asked again for what is under it. */
  provider: string;
  data: unknown;
}

export interface TextEdit {
  from: number;
  to: number;
  insert: string;
}

/** One completion, offsets in UTF-16 of the version it was asked at. */
export interface CompletionItem extends TextEdit {
  label: string;
  detail?: string;
  kind?: string;
  additionalEdits?: TextEdit[];
  documentation?: string;
  sort: string;
  filter: string;
  deprecated: boolean;
  /** What to select in `insert` once it is in, from its start; its end without it. */
  select?: [number, number];
  /** `insert` is a template with fields to fill in (`${name}`, `${1:name}`, `${0}`). */
  snippet?: boolean;
}

export interface Completions {
  version: number;
  items: CompletionItem[];
  incomplete: boolean;
}

export interface HoverAnswer {
  markdown: string;
  from?: number;
  to?: number;
}

/** A place in a file: zero-based lines, UTF-16 columns; `preview` the text of its line, when known. */
export interface Target {
  path: string;
  range: { start: { line: number; character: number }; end: { line: number; character: number } };
  preview?: string;
}

/** How the editor reaches the document's servers. */
export interface LanguageProvider {
  info(): LanguageInfo;
  completion(version: number, offset: number, trigger: string | null): Promise<Completions>;
  hover(version: number, offset: number): Promise<HoverAnswer | null>;
  definition(version: number, offset: number): Promise<Target[]>;
  implementation(version: number, offset: number): Promise<Target[]>;
  typeDefinition(version: number, offset: number): Promise<Target[]>;
  references(version: number, offset: number): Promise<Target[]>;
  /** The items of hierarchy `kind` at `offset`. */
  hierarchy(version: number, offset: number, kind: HierarchyKind): Promise<HierarchyItem[]>;
  /** What is in `direction` of `item`, asked of the provider that answered it. */
  hierarchyChildren(kind: HierarchyKind, direction: HierarchyDirection, item: HierarchyItem): Promise<HierarchyItem[]>;
  /** Shows a hierarchy whose top is `items`. */
  showHierarchy?(kind: HierarchyKind, items: HierarchyItem[]): void;
  /**
   * Shows a place: the editor's own file or another one. `name`, when given, is the name
   * declared there: where the place does not hold it, its declaration in the file is shown.
   */
  open(target: Target, name?: string): void;
  /** Lets the user pick one of several places found; without it the first is shown. */
  choose?(targets: Target[], kind: PlaceKind): void;
  /** The parameters of the call at `offset`, asked by typing `trigger` or not. */
  signatureHelp?(version: number, offset: number, trigger: string | null): Promise<SignatureHelpAnswer | null>;
  /** The inlay hints of `from..to`. */
  inlayHints?(version: number, from: number, to: number): Promise<InlayHint[]>;
  /** How completions that name a file or folder look; plain without it. */
  filePicture?: FilePicture;
  /** The document's live templates, which need no language server. */
  templates?: TemplateProvider;
  /** Says a jump, the documentation or the parameters the user asked for found nothing. */
  none?(kind: PlaceKind | "documentation" | "typeHierarchy" | "callHierarchy" | "parameterInfo"): void;
}

/** How long a question waits for the editor's typing to reach the core. */
const SETTLE_MS = 2000;

/**
 * The version the core has confirmed once every local change reached it, or `null` if they
 * did not within the time allowed.
 */
export function settled(sync: DocumentSync, timeout = SETTLE_MS): Promise<number | null> {
  if (sync.settled) return Promise.resolve(sync.version);
  return new Promise((resolve) => {
    const timer = setTimeout(() => {
      stop();
      resolve(null);
    }, timeout);
    // The version moves before the batch it confirms is let go: look once the call is done.
    const stop = sync.onVersion(() =>
      queueMicrotask(() => {
        if (!sync.settled) return;
        clearTimeout(timer);
        stop();
        resolve(sync.version);
      }),
    );
  });
}

/** Whether the text is still what the answer was asked about. */
function unchanged(sync: DocumentSync, version: number): boolean {
  return sync.settled && sync.version === version;
}

const WORD = /[\p{L}\p{N}_$]+$/u;

/** The CodeMirror completion type of a kind, so the list shows its icon. */
export function completionType(kind: string | undefined): string | undefined {
  switch (kind) {
    case "method":
    case "constructor":
      return "method";
    case "function":
      return "function";
    case "field":
    case "property":
      return "property";
    case "variable":
    case "value":
    case "reference":
      return "variable";
    case "class":
    case "struct":
      return "class";
    case "interface":
      return "interface";
    case "module":
      return "namespace";
    case "folder":
    case "file":
      return kind;
    case "enum":
      return "enum";
    case "enumMember":
    case "constant":
      return "constant";
    case "keyword":
    case "operator":
      return "keyword";
    case "typeParameter":
    case "unit":
      return "type";
    default:
      return kind ? "text" : undefined;
  }
}

/** The CodeMirror result for `answer`, asked at `offset`. */
export function completionResult(answer: Completions, offset: number): CompletionResult | null {
  if (answer.items.length === 0) return null;
  // The range most items replace is the list's; the others apply their own (a postfix
  // template replaces the expression before the dot, but is matched against the word after it).
  const counts = new Map<number, number>();
  for (const item of answer.items) counts.set(item.from, (counts.get(item.from) ?? 0) + 1);
  let from = offset;
  let most = 0;
  for (const [start, count] of counts) {
    if (count > most || (count === most && start > from)) [from, most] = [start, count];
  }
  const options: Completion[] = answer.items.map((item, index) => {
    const extra = item.additionalEdits ?? [];
    const own = item.from === from && item.to === offset && extra.length === 0 && !item.select && !item.insert.endsWith(";");
    const type = completionType(item.kind);
    const documentation = item.documentation;
    if (item.snippet) {
      const fill = snippet(item.insert);
      return {
        label: item.filter || item.label,
        displayLabel: item.label,
        ...(item.detail ? { detail: item.detail } : {}),
        ...(type ? { type } : {}),
        ...(documentation ? { info: () => markdownElement(documentation) } : {}),
        boost: Math.max(-99, 99 - index),
        apply: (view: EditorView, completion: Completion, applyFrom: number, applyTo: number) => {
          const end = item.to + (applyTo - offset);
          fill(view, completion, item.from === from ? applyFrom : item.from, Math.max(end, applyTo));
        },
      };
    }
    return {
      label: item.filter || item.label,
      displayLabel: item.label,
      ...(item.detail ? { detail: item.detail } : {}),
      ...(type ? { type } : {}),
      ...(documentation ? { info: () => markdownElement(documentation) } : {}),
      // The server's order: the list ranks by match, then by this.
      boost: Math.max(-99, 99 - index),
      apply: own
        ? item.insert
        : (view: EditorView, _completion: Completion, applyFrom: number, applyTo: number) => {
            // Typing since the question moves the end of the replaced word.
            const end = item.to + (applyTo - offset);
            const start = item.from === from ? applyFrom : item.from;
            // A statement whose semicolon is there already does not get a second one.
            const after = Math.max(end, applyTo);
            const insert =
              item.insert.endsWith(";") && view.state.sliceDoc(after, after + 1) === ";" ? item.insert.slice(0, -1) : item.insert;
            const changes: ChangeSpec[] = [
              { from: start, to: after, insert },
              ...extra.filter((e) => e.to <= from || e.from >= item.to).map((e) => ({ ...e })),
            ];
            const main = view.state.changes(changes);
            const cursor = main.mapPos(after, 1);
            const written = cursor - insert.length;
            const selection = item.select
              ? { anchor: written + item.select[0], head: written + item.select[1] }
              : { anchor: cursor };
            view.dispatch({ changes: main, selection, userEvent: "input.complete", scrollIntoView: true });
          },
    };
  });
  return {
    from,
    to: offset,
    options,
    // The server filters an incomplete list again as the word grows.
    ...(answer.incomplete ? {} : { validFor: /^[\p{L}\p{N}_$]*$/u }),
    filter: true,
  };
}

function completionSource(provider: LanguageProvider, sync: DocumentSync): CompletionSource {
  return async (context: CompletionContext) => {
    const info = provider.info();
    if (!info.completion) return null;
    const before = context.state.sliceDoc(Math.max(0, context.pos - 1), context.pos);
    const trigger = info.triggerCharacters.includes(before) ? before : null;
    if (!context.explicit && !trigger && !context.matchBefore(WORD)) return null;
    const version = await settled(sync);
    if (version === null || context.aborted) return null;
    const offset = context.pos;
    try {
      const answer = await provider.completion(version, offset, context.explicit ? null : trigger);
      if (context.aborted || answer.version !== version) return null;
      return completionResult(answer, offset);
    } catch {
      return null;
    }
  };
}

/**
 * What sanitizing keeps of rendered Markdown: no images (nothing loads from elsewhere), no
 * styles, no forms; links of any scheme but those that run code.
 */
const SANITIZE = {
  FORBID_TAGS: ["img", "style", "form", "input", "button", "textarea", "select", "iframe", "object", "embed", "svg", "math"],
  FORBID_ATTR: ["style", "class", "id"],
  ALLOWED_URI_REGEXP: /^(?!(?:javascript|vbscript|data):)(?:[a-z][a-z0-9+.-]*:|[^a-z]|[a-z+.-]+(?:[^a-z+.\-:]|$))/i,
};

/**
 * Markdown (with HTML in it, as Javadoc has) shown as elements, sanitized. A link to what the
 * IDE opens (a file, a library's class) is followed with `open`; another only shows where it
 * goes, as the page itself never navigates.
 */
export function markdownElement(markdown: string, open?: (path: string) => void): HTMLElement {
  const root = document.createElement("div");
  root.className = "cm-df-markdown";
  root.innerHTML = DOMPurify.sanitize(renderMarkdown(markdown), SANITIZE);
  for (const link of root.querySelectorAll("a")) {
    const href = link.getAttribute("href") ?? "";
    const path = linkPath(href);
    link.removeAttribute("href");
    link.setAttribute("role", "link");
    if (path && open) {
      link.className = "cm-df-markdown-link";
      // The editor keeps its selection, and the tooltip stays until the click is done.
      link.addEventListener("mousedown", (event) => event.preventDefault());
      link.addEventListener("click", (event) => {
        event.preventDefault();
        open(path);
      });
    } else if (href) {
      link.title = href;
    }
  }
  return root;
}

/**
 * A model's answer as sanitized HTML, for the AI panels: Markdown only, HTML in it shown as
 * text. Links keep their `href`; the page showing them decides what a click does.
 */
export function modelMarkdownHtml(markdown: string): string {
  return DOMPurify.sanitize(renderModelMarkdown(markdown), SANITIZE);
}

/** What starts the id of a heading in `documentMarkdownHtml`. */
export const HEADING_PREFIX = "user-content-";

/**
 * A document of the project as sanitized HTML, for its preview. Nothing in it is loaded by
 * itself: a picture's address is in `data-src`, for the page to give it what it shows. Links
 * keep their `href`; the page decides what a click does. Classes go, as the page's own would
 * let a document cover it.
 */
export function documentMarkdownHtml(markdown: string): string {
  const clean = DOMPurify.sanitize(renderDocumentMarkdown(markdown), {
    ...SANITIZE,
    FORBID_TAGS: [...SANITIZE.FORBID_TAGS.filter((tag) => tag !== "img"), "video", "audio", "source", "picture"],
    FORBID_ATTR: ["style", "class", "srcset", "background"],
    SANITIZE_NAMED_PROPS: true,
    // With the addresses as text, not yet in a page that would load them.
    RETURN_DOM: true,
  });
  if (!clean) return "";
  for (const image of clean.querySelectorAll("img")) {
    image.setAttribute("data-src", image.getAttribute("src") ?? "");
    image.removeAttribute("src");
  }
  return clean.innerHTML;
}

/** A target at the start of the file at `path`: where a link to it goes. */
function atStart(path: string): Target {
  const start = { line: 0, character: 0 };
  return { path, range: { start, end: start } };
}

/** The hover at `pos` as a tooltip, or `null` when there is none (or the text moved on). */
async function hoverAt(
  view: EditorView,
  provider: LanguageProvider,
  sync: DocumentSync,
  pos: number,
  wait: number,
): Promise<Tooltip | null> {
  if (!provider.info().hover) return null;
  const version = await settled(sync, wait);
  if (version === null) return null;
  const answer = await provider.hover(version, pos);
  if (!answer || !answer.markdown.trim() || !unchanged(sync, version)) return null;
  const length = view.state.doc.length;
  const from = Math.min(answer.from ?? pos, length);
  const to = Math.min(answer.to ?? pos, length);
  return {
    pos: from,
    end: Math.max(to, from),
    above: true,
    create: () => ({ dom: markdownElement(answer.markdown, (path) => provider.open(atStart(path))) }),
  };
}

function hoverSource(provider: LanguageProvider, sync: DocumentSync) {
  return (view: EditorView, pos: number): Promise<Tooltip | null> =>
    hoverAt(view, provider, sync, pos, 500).catch(() => null);
}

/** Shows or hides the documentation asked for at the cursor. */
const setDocumentation = StateEffect.define<Tooltip | null>();

/** The documentation asked for, shown until Escape, an edit or the cursor moves. */
const documentation = StateField.define<Tooltip | null>({
  create: () => null,
  update(shown, tr) {
    for (const effect of tr.effects) if (effect.is(setDocumentation)) return effect.value;
    return shown && (tr.docChanged || tr.selection) ? null : shown;
  },
  provide: (field) => showTooltip.from(field),
});

/**
 * Shows the documentation of what is at `pos` (quick documentation), or says there is none;
 * false when nothing was found.
 */
export async function showDocumentation(
  view: EditorView,
  provider: LanguageProvider,
  sync: DocumentSync,
  pos: number,
): Promise<boolean> {
  const head = view.state.selection.main.head;
  const tooltip = await hoverAt(view, provider, sync, pos, SETTLE_MS);
  // The user moved on while it was asked.
  if (view.state.selection.main.head !== head) return false;
  if (!tooltip) {
    provider.none?.("documentation");
    return false;
  }
  view.dispatch({ effects: setDocumentation.of(tooltip) });
  return true;
}

/** The documentation shown at the cursor, if any. */
export function shownDocumentation(state: EditorState): Tooltip | null {
  return state.field(documentation, false) ?? null;
}

/** Hides the documentation shown, if any. */
function hideDocumentation(view: EditorView): boolean {
  if (!view.state.field(documentation, false)) return false;
  view.dispatch({ effects: setDocumentation.of(null) });
  return true;
}

/** Goes to what `kind` looks for at `pos`: one place at once, several to choose from; false when nothing is found. */
export async function goToPlace(
  kind: PlaceKind,
  view: EditorView,
  provider: LanguageProvider,
  sync: DocumentSync,
  pos: number,
): Promise<boolean> {
  if (!provider.info()[kind]) {
    provider.none?.(kind);
    return false;
  }
  const version = await settled(sync);
  if (version === null) return false;
  const targets = await provider[kind](version, pos);
  if (view.state.doc.length < pos) return false;
  const [first] = targets;
  if (!first) {
    provider.none?.(kind);
    return false;
  }
  // Usages are listed however many: one is often the declaration itself.
  if ((targets.length > 1 || kind === "references") && provider.choose) provider.choose(targets, kind);
  else provider.open(first, kind === "definition" ? wordAt(view, pos) : undefined);
  return true;
}

/** The word at `pos`, if any. */
function wordAt(view: EditorView, pos: number): string | undefined {
  const word = view.state.wordAt(pos);
  return word ? view.state.sliceDoc(word.from, word.to) : undefined;
}

/** Shows hierarchy `kind` of what is at `pos`; false when nothing answers. */
export async function showHierarchyAt(
  kind: HierarchyKind,
  view: EditorView,
  provider: LanguageProvider,
  sync: DocumentSync,
  pos: number,
): Promise<boolean> {
  const capability = kind === "type" ? "typeHierarchy" : "callHierarchy";
  if (!provider.info()[capability]) {
    provider.none?.(capability);
    return false;
  }
  const version = await settled(sync);
  if (version === null) return false;
  const items = await provider.hierarchy(version, pos, kind);
  if (view.state.doc.length < pos) return false;
  if (items.length === 0) {
    provider.none?.(capability);
    return false;
  }
  provider.showHierarchy?.(kind, items);
  return true;
}

/** Goes to the definition of what is at `pos`; false when the servers cannot tell. */
export function goToDefinition(view: EditorView, provider: LanguageProvider, sync: DocumentSync, pos: number): Promise<boolean> {
  return goToPlace("definition", view, provider, sync, pos);
}

/** Whether the key that makes a click go to a definition is down: Cmd on macOS, Ctrl elsewhere. */
export function definitionKey(event: MouseEvent | KeyboardEvent): boolean {
  return /Mac/.test(navigator.platform) ? event.metaKey : event.ctrlKey;
}

/** Underlines the word a click with that key would go to the definition of. */
const setDefinitionLink = StateEffect.define<{ from: number; to: number } | null>();

const definitionLinkField = StateField.define<DecorationSet>({
  create: () => Decoration.none,
  update(links, transaction) {
    let next = links.map(transaction.changes);
    for (const effect of transaction.effects) {
      if (effect.is(setDefinitionLink)) {
        next = effect.value ? Decoration.set([Decoration.mark({ class: "cm-df-definition-link" }).range(effect.value.from, effect.value.to)]) : Decoration.none;
      }
    }
    return next;
  },
  provide: (field) => EditorView.decorations.from(field),
});

/**
 * While the definition key is down, the word under the pointer looks like a link when the
 * servers know where it is defined: asked once the pointer rests on it, the answer kept for the
 * word until the text changes.
 */
function definitionLinks(provider: LanguageProvider, sync: DocumentSync): Extension {
  const plugin = ViewPlugin.define((view) => {
    let shown: { from: number; to: number } | null = null;
    let pending: ReturnType<typeof setTimeout> | null = null;
    let asked = 0;
    let pointer: { x: number; y: number } | null = null;
    const known = new Map<string, boolean>();
    let knownFor = view.state.doc;
    const show = (range: { from: number; to: number } | null) => {
      if (shown?.from === range?.from && shown?.to === range?.to) return;
      shown = range;
      view.dispatch({ effects: setDefinitionLink.of(range) });
    };
    const clear = () => {
      if (pending) clearTimeout(pending);
      pending = null;
      asked += 1;
      show(null);
    };
    const look = (held: boolean) => {
      if (!held || !pointer || !provider.info().definition) return clear();
      const pos = view.posAtCoords(pointer);
      const word = pos === null ? null : view.state.wordAt(pos);
      if (pos === null || !word) return clear();
      if (shown && shown.from === word.from && shown.to === word.to) return;
      if (knownFor !== view.state.doc) {
        known.clear();
        knownFor = view.state.doc;
      }
      const key = `${word.from}:${word.to}`;
      const answer = known.get(key);
      if (answer !== undefined) return answer ? show({ from: word.from, to: word.to }) : clear();
      show(null);
      if (pending) clearTimeout(pending);
      const ask = ++asked;
      pending = setTimeout(() => {
        pending = null;
        void (async () => {
          const version = await settled(sync, 300);
          if (version === null || ask !== asked) return;
          const targets = await provider.definition(version, pos).catch(() => []);
          if (ask !== asked) return;
          known.set(key, targets.length > 0);
          if (targets.length > 0) show({ from: word.from, to: word.to });
        })();
      }, 80);
    };
    const onKey = (event: KeyboardEvent) => look(definitionKey(event));
    const onBlur = () => clear();
    window.addEventListener("keydown", onKey);
    window.addEventListener("keyup", onKey);
    window.addEventListener("blur", onBlur);
    return {
      update(update) {
        if (update.docChanged) clear();
      },
      destroy() {
        clear();
        window.removeEventListener("keydown", onKey);
        window.removeEventListener("keyup", onKey);
        window.removeEventListener("blur", onBlur);
      },
      track(event: MouseEvent) {
        pointer = { x: event.clientX, y: event.clientY };
        look(definitionKey(event));
      },
      leave() {
        pointer = null;
        clear();
      },
    };
  });
  return [
    definitionLinkField,
    plugin,
    EditorView.domEventHandlers({
      mousemove(event, view) {
        view.plugin(plugin)?.track(event);
        return false;
      },
      mouseleave(_event, view) {
        view.plugin(plugin)?.leave();
        return false;
      },
    }),
  ];
}

/**
 * Completion, hovers and jumps for `provider`: to the declaration (F12, Mod-b, Mod-click), to
 * implementations (Mod-Alt-b, Mod-Alt-click), to the type's declaration (Mod-Shift-b) and to
 * usages (Alt-F7), and the type and call hierarchies (Ctrl-h, Ctrl-Alt-h).
 */
export function language(provider: LanguageProvider, sync: DocumentSync, onError: (reason: unknown) => void): Extension {
  const jump = (kind: PlaceKind) => (view: EditorView, pos: number) => {
    void goToPlace(kind, view, provider, sync, pos).catch(onError);
    return true;
  };
  const definition = jump("definition");
  const atCursor = (kind: PlaceKind) => (view: EditorView) => jump(kind)(view, view.state.selection.main.head);
  const hierarchyAtCursor = (kind: HierarchyKind) => (view: EditorView) => {
    if (!provider.info()[kind === "type" ? "typeHierarchy" : "callHierarchy"]) return false;
    void showHierarchyAt(kind, view, provider, sync, view.state.selection.main.head).catch(onError);
    return true;
  };
  return [
    autocompletion({
      override: [completionSource(provider, sync), templateSource(() => provider.templates, () => settled(sync))],
      activateOnTyping: true,
      icons: true,
      addToOptions: fileIcons(provider.filePicture),
      maxRenderedOptions: 200,
    }),
    fileIconTheme,
    hoverTooltip(hoverSource(provider, sync), { hideOnChange: true, hoverTime: 400 }),
    documentation,
    signatureHelp(signatureSource(provider, () => settled(sync)), onError),
    inlayHints(
      {
        enabled: () => Boolean(provider.info().inlayHints && provider.inlayHints),
        ask: (version, from, to) => provider.inlayHints?.(version, from, to) ?? Promise.resolve([]),
        settled: () => settled(sync),
        version: () => sync.version,
      },
      onError,
    ),
    definitionLinks(provider, sync),
    keymap.of([
      { key: "Escape", run: hideDocumentation },
      { key: "F12", run: atCursor("definition") },
      { key: "Mod-b", run: atCursor("definition") },
      { key: "Mod-Alt-b", run: atCursor("implementation") },
      { key: "Mod-Shift-b", run: atCursor("typeDefinition") },
      { key: "Alt-F7", run: atCursor("references") },
    ]),
    // Above the platform's own Ctrl-h (delete backward on macOS), and Tab's indenting.
    Prec.high(
      keymap.of([
        { key: "Tab", run: expandTemplate(() => provider.templates, sync, () => settled(sync), onError) },
        { key: "Ctrl-h", run: hierarchyAtCursor("type") },
        { key: "Ctrl-Alt-h", run: hierarchyAtCursor("call") },
      ]),
    ),
    EditorView.domEventHandlers({
      mousedown(event, view) {
        if (!definitionKey(event) || event.button !== 0 || event.shiftKey) return false;
        const kind: PlaceKind = event.altKey ? "implementation" : "definition";
        if (!provider.info()[kind]) return false;
        const pos = view.posAtCoords({ x: event.clientX, y: event.clientY });
        if (pos === null) return false;
        event.preventDefault();
        return (kind === "definition" ? definition : jump(kind))(view, pos);
      },
    }),
  ];
}
