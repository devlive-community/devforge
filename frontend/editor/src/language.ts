// Language services in the editor: completion, hovers and go to definition, answered by the
// language servers the core runs for the document. The core answers about the text of a
// version it has confirmed, so a question waits until the editor's typing has reached it.

import {
  autocompletion,
  type Completion,
  type CompletionContext,
  type CompletionResult,
  type CompletionSource,
} from "@codemirror/autocomplete";
import { type ChangeSpec, type Extension } from "@codemirror/state";
import { EditorView, type Tooltip, hoverTooltip, keymap } from "@codemirror/view";

import type { DocumentSync } from "./sync.ts";

/** What the document's servers can do. */
export interface LanguageInfo {
  completion: boolean;
  hover: boolean;
  definition: boolean;
  triggerCharacters: string[];
}

export const NO_LANGUAGE: LanguageInfo = { completion: false, hover: false, definition: false, triggerCharacters: [] };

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

/** A place in a file: zero-based lines, UTF-16 columns. */
export interface Target {
  path: string;
  range: { start: { line: number; character: number }; end: { line: number; character: number } };
}

/** How the editor reaches the document's servers. */
export interface LanguageProvider {
  info(): LanguageInfo;
  completion(version: number, offset: number, trigger: string | null): Promise<Completions>;
  hover(version: number, offset: number): Promise<HoverAnswer | null>;
  definition(version: number, offset: number): Promise<Target[]>;
  /** Shows a definition: the editor's own file or another one. */
  open(target: Target): void;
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
    case "folder":
    case "file":
      return "namespace";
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
  // The range most items replace is the list's; the others apply their own.
  const from = answer.items.reduce((least, item) => Math.min(least, item.from), offset);
  const options: Completion[] = answer.items.map((item, index) => {
    const extra = item.additionalEdits ?? [];
    const own = item.from === from && item.to === offset && extra.length === 0;
    const type = completionType(item.kind);
    const documentation = item.documentation;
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
            const changes: ChangeSpec[] = [
              { from: item.from === from ? applyFrom : item.from, to: Math.max(end, applyTo), insert: item.insert },
              ...extra.filter((e) => e.to <= from || e.from >= item.to).map((e) => ({ ...e })),
            ];
            const main = view.state.changes(changes);
            const cursor = main.mapPos(Math.max(end, applyTo), 1);
            view.dispatch({ changes: main, selection: { anchor: cursor }, userEvent: "input.complete", scrollIntoView: true });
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

/** A small Markdown view: paragraphs, fenced code, inline code, bold, italics and links' text. */
export function markdownElement(markdown: string): HTMLElement {
  const root = document.createElement("div");
  root.className = "cm-df-markdown";
  const lines = markdown.replace(/\r\n?/g, "\n").split("\n");
  let paragraph: string[] = [];
  const flush = () => {
    const text = paragraph.join(" ").trim();
    paragraph = [];
    if (!text) return;
    const p = document.createElement("p");
    appendInline(p, text);
    root.append(p);
  };
  for (let i = 0; i < lines.length; i += 1) {
    const line = lines[i] ?? "";
    const fence = /^\s*(```|~~~)/.exec(line);
    if (fence) {
      flush();
      const code: string[] = [];
      for (i += 1; i < lines.length && !(lines[i] ?? "").trimStart().startsWith(fence[1] ?? "```"); i += 1) {
        code.push(lines[i] ?? "");
      }
      const pre = document.createElement("pre");
      pre.textContent = code.join("\n");
      root.append(pre);
    } else if (/^\s*([-*_])\s*\1\s*\1[\s\-*_]*$/.test(line)) {
      flush();
      root.append(document.createElement("hr"));
    } else if (line.trim() === "") {
      flush();
    } else {
      paragraph.push(line.replace(/^#{1,6}\s+/, "").replace(/^\s*[-*]\s+/, "• "));
    }
  }
  flush();
  return root;
}

/** Inline Markdown as text nodes and elements; nothing is parsed as HTML. */
function appendInline(parent: HTMLElement, text: string): void {
  const pattern = /`([^`]+)`|\*\*([^*]+)\*\*|__([^_]+)__|\*([^*]+)\*|\[([^\]]+)\]\([^)]*\)|\\([\\`*_[\]()#.!-])/g;
  let last = 0;
  for (const match of text.matchAll(pattern)) {
    const at = match.index ?? 0;
    if (at > last) parent.append(text.slice(last, at));
    last = at + match[0].length;
    if (match[1] !== undefined) {
      const code = document.createElement("code");
      code.textContent = match[1];
      parent.append(code);
    } else if (match[2] !== undefined || match[3] !== undefined) {
      const strong = document.createElement("strong");
      strong.textContent = match[2] ?? match[3] ?? "";
      parent.append(strong);
    } else if (match[4] !== undefined) {
      const em = document.createElement("em");
      em.textContent = match[4];
      parent.append(em);
    } else {
      parent.append(match[5] ?? match[6] ?? "");
    }
  }
  if (last < text.length) parent.append(text.slice(last));
}

function hoverSource(provider: LanguageProvider, sync: DocumentSync) {
  return async (view: EditorView, pos: number): Promise<Tooltip | null> => {
    if (!provider.info().hover) return null;
    const version = await settled(sync, 500);
    if (version === null) return null;
    let answer: HoverAnswer | null;
    try {
      answer = await provider.hover(version, pos);
    } catch {
      return null;
    }
    if (!answer || !answer.markdown.trim() || !unchanged(sync, version)) return null;
    const length = view.state.doc.length;
    const from = Math.min(answer.from ?? pos, length);
    const to = Math.min(answer.to ?? pos, length);
    return {
      pos: from,
      end: Math.max(to, from),
      above: true,
      create: () => ({ dom: markdownElement(answer.markdown) }),
    };
  };
}

/** Goes to the definition of what is at `pos`; false when the servers cannot tell. */
export async function goToDefinition(view: EditorView, provider: LanguageProvider, sync: DocumentSync, pos: number): Promise<boolean> {
  if (!provider.info().definition) return false;
  const version = await settled(sync);
  if (version === null) return false;
  const targets = await provider.definition(version, pos);
  const target = targets[0];
  if (!target || view.state.doc.length < pos) return false;
  provider.open(target);
  return true;
}

/** Completion, hovers and go to definition (F12, Mod-b, Mod-click) for `provider`. */
export function language(provider: LanguageProvider, sync: DocumentSync, onError: (reason: unknown) => void): Extension {
  const definition = (view: EditorView, pos: number) => {
    void goToDefinition(view, provider, sync, pos).catch(onError);
    return true;
  };
  return [
    autocompletion({
      override: [completionSource(provider, sync)],
      activateOnTyping: true,
      icons: true,
      maxRenderedOptions: 200,
    }),
    hoverTooltip(hoverSource(provider, sync), { hideOnChange: true, hoverTime: 400 }),
    keymap.of([
      { key: "F12", run: (view) => definition(view, view.state.selection.main.head) },
      { key: "Mod-b", run: (view) => definition(view, view.state.selection.main.head) },
    ]),
    EditorView.domEventHandlers({
      mousedown(event, view) {
        const mod = /Mac/.test(navigator.platform) ? event.metaKey : event.ctrlKey;
        if (!mod || event.button !== 0 || !provider.info().definition) return false;
        const pos = view.posAtCoords({ x: event.clientX, y: event.clientY });
        if (pos === null) return false;
        event.preventDefault();
        return definition(view, pos);
      },
    }),
  ];
}
