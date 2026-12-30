// The editor view: CodeMirror showing a document the core owns. Typing applies at once and is
// handed to a DocumentSync; undo, redo and save are the core's, so the view keeps no history.

import { closeBrackets, closeBracketsKeymap, snippet } from "@codemirror/autocomplete";
import { defaultKeymap, indentWithTab } from "@codemirror/commands";
import { bracketMatching, foldKeymap, indentOnInput, indentUnit } from "@codemirror/language";
import { highlightSelectionMatches, searchKeymap } from "@codemirror/search";
import { Annotation, ChangeSet, Compartment, EditorState, type Extension, Prec, Transaction } from "@codemirror/state";
import {
  EditorView,
  crosshairCursor,
  drawSelection,
  dropCursor,
  highlightActiveLine,
  highlightActiveLineGutter,
  highlightSpecialChars,
  keymap,
  lineNumbers,
  rectangularSelection,
} from "@codemirror/view";

import { completionClosers } from "./closers.ts";
import { indentedWithTabs } from "./indentation.ts";
import { agentBase, type AgentChangeHandlers, agentChanges, agentChangesOf, coreOrigin, setAgentBase } from "./agentChanges.ts";
import { annotations, hasAnnotations, setAnnotations, type AnnotationLine } from "./annotations.ts";
import { coverage, setCoverage, type CoverageLines } from "./coverage.ts";
import { refreshRunResults, runPlaces, setRunPlaces, type RunPlace, type RunPlaceHandlers } from "./runPlaces.ts";
import { lineMarkers, setLineMarkers, type LineMarkerHandlers, type LineMarkerInfo } from "./lineMarkers.ts";
import { minimap } from "./minimap.ts";
import { WIDTH as STRIP, overview } from "./overview.ts";
import { bracketColors } from "./bracketColors.ts";
import { indentGuides } from "./indentGuides.ts";
import { type ChangeHandlers, changeMarkers, gotoChange, rollbackChanges, rollbackSelected, setChangeBase } from "./changeMarkers.ts";
import type { LineChange } from "./lineChanges.ts";
import {
  type BreakpointOptions,
  type BreakpointSpec,
  breakpoints,
  setBreakpoints,
  setExecutionLine,
  toggleBreakpoint,
} from "./breakpoints.ts";
import { macroGroup, macroRecorder, noteChange, noteCommand, noteUndo } from "./macro.ts";
import { pastedPictures } from "./pictures.ts";
import { type Bookmark, bookmarks, currentBookmarks, sameBookmarks, setBookmarks, toggleBookmark } from "./bookmarks.ts";
import { DecorationLayers, admission, decorations } from "./decorations.ts";
import {
  type OutlineAnswer,
  type OutlineNode,
  type StructureDiagnostic,
  type StructureParams,
  currentStructure,
  editorOutline,
  editorStructure,
  expandSelection,
  highlightList,
  outlinePath,
  samePath,
  showOutline,
  showStructure,
  shrinkSelection,
  structure,
} from "./structure.ts";
import { type ConflictTexts, conflicts } from "./conflicts.ts";
import { declarationOf } from "./declarations.ts";
import { textDifference } from "./difference.ts";
import {
  type HierarchyKind,
  type LanguageProvider,
  type PlaceKind,
  type TextEdit,
  goToPlace,
  language,
  settled,
  showDocumentation,
  showHierarchyAt,
} from "./language.ts";
import { type CommentSigns, commentSigns, isLineCommand, runLineCommand, withoutWindowKeys } from "./lines.ts";
import { type AttachKeys, type KeysHost, keysFor, keysGroup } from "./keys.ts";
import { inlayHintsShown, refreshInlayHints } from "./inlay.ts";
import { inlineCompletion, type InlineSource } from "./inlineCompletion.ts";
import { showSignatures, signatureSource } from "./signature.ts";
import { type LineNoteSource, lineNotes, refreshLineNotes } from "./lineNotes.ts";
import { type ColorSource, colorSource, colorSwatches } from "./colorSwatches.ts";
import { type SearchTexts, runSearchCommand, searchBar } from "./searchBar.ts";
import { stickyLines } from "./stickyLines.ts";
import { DocumentSync, type SyncChannel } from "./sync.ts";
import { todoNotes } from "./todoNotes.ts";

/** Marks transactions that come from the core, so they are not sent back. */
const fromCore = Annotation.define<boolean>();

/** Consecutive typing within this many milliseconds undoes as one step. */
const GROUP_PAUSE_MS = 1200;

/** The jumps `run` takes, by command. */
const JUMPS: Partial<Record<string, PlaceKind>> = {
  gotoDeclaration: "definition",
  gotoImplementation: "implementation",
  gotoTypeDeclaration: "typeDefinition",
  findUsages: "references",
};

/** The hierarchies `run` shows, by command. */
const HIERARCHIES: Partial<Record<string, HierarchyKind>> = {
  typeHierarchy: "type",
  callHierarchy: "call",
};

/** The editor settings the user can change. */
export interface EditorOptionsValues {
  fontSize: number;
  tabSize: number;
  insertSpaces: boolean;
  wordWrap: boolean;
  lineNumbers: boolean;
  inlayHints: boolean;
  /** Whether the class and method of the first line stay in sight. */
  stickyLines: boolean;
  /** Whether a swatch is before each color. */
  colors: boolean;
  /** Whether problems, changes, notes and search results are marked beside the scroll bar. */
  overview: boolean;
  /** Whether a small picture of the text is right of it. */
  minimap: boolean;
  /** Whether lines show how deep the text is indented. */
  indentGuides: boolean;
  /** Whether brackets are colored by how deep they are. */
  bracketColors: boolean;
  /** The regular expression of the notes to mark (TODO, FIXME); empty for none. */
  todoPattern: string;
}

export const DEFAULT_OPTIONS: EditorOptionsValues = {
  fontSize: 13,
  tabSize: 4,
  insertSpaces: true,
  wordWrap: false,
  lineNumbers: true,
  inlayHints: true,
  stickyLines: true,
  colors: true,
  overview: true,
  minimap: false,
  indentGuides: true,
  bracketColors: true,
  todoPattern: "\\bTODO\\b|\\bFIXME\\b",
};

/** How one file is indented; what is not there is as the settings say. */
export interface Indentation {
  tabs?: boolean;
  /** The columns of a level. */
  size?: number;
  /** The columns of a tab. */
  tabWidth?: number;
}

/** The extensions for a set of editor settings, in a file that is indented as `own` says. */
export function optionExtensions(options: EditorOptionsValues, own: Indentation = {}): Extension {
  const size = own.size ?? options.tabSize;
  const tabs = own.tabs ?? !options.insertSpaces;
  return [
    EditorView.theme({ "&": { fontSize: `${options.fontSize}px` } }),
    EditorState.tabSize.of(own.tabWidth ?? size),
    indentUnit.of(tabs ? "\t" : " ".repeat(size)),
    options.wordWrap ? EditorView.lineWrapping : [],
    options.lineNumbers ? [lineNumbers(), highlightActiveLineGutter()] : [],
    inlayHintsShown.of(options.inlayHints),
    options.stickyLines ? stickyLines() : [],
    options.colors ? colorSwatches() : [],
    options.overview ? overview() : [],
    options.minimap ? minimap(options.overview ? STRIP : 0) : [],
    options.indentGuides ? indentGuides() : [],
    options.bracketColors ? bracketColors() : [],
    todoNotes(options.todoPattern),
  ];
}

/** Calls `onPath` when the outline path at the cursor changes. */
function pathListener(onPath: (path: OutlineNode[] | null) => void): Extension {
  let shown: OutlineNode[] | null = null;
  return EditorView.updateListener.of((update) => {
    const { outline } = currentStructure(update.state);
    const path = outline.length === 0 ? null : outlinePath(outline, update.state.selection.main.head);
    if (path === shown || (path && shown && samePath(path, shown))) return;
    shown = path;
    onPath(path);
  });
}

export interface EditorOptions {
  /** Where the text has colors, and what a press on one does. */
  colors?: ColorSource | undefined;
  /** This window's label. */
  me: string;
  /** The user's editor settings at creation. */
  options?: EditorOptionsValues;
  text: string;
  version: number;
  channel: SyncChannel;
  undo(): void;
  redo(): void;
  save(): void;
  onError?: (reason: unknown) => void;
  /** Gets a key pressed in the text before the editor acts on it; true when it was for it. */
  onKey?: (event: KeyboardEvent) => boolean;
  /** Keeps a pasted picture; resolves with what stands for it in the text, `cursor` in it. */
  onPastePicture?: ((picture: File, selected: string) => Promise<{ text: string; cursor: number } | null>) | undefined;
  /** The document's language servers, if the page reaches them. */
  language?: LanguageProvider;
  /** Text suggested at the cursor, if the page asks plugins for it. */
  inline?: InlineSource;
  /** Breakpoints in a gutter, if the page keeps them. */
  breakpoints?: BreakpointOptions;
  /** Lines can be bookmarked; called with the file's bookmarks when the user changed them. */
  onBookmarks?: (bookmarks: Bookmark[]) => void;
  /** The words of the buttons that resolve merge conflicts left in the text. */
  conflicts?: ConflictTexts;
  /** The words of the bar that finds and replaces. */
  search: SearchTexts;
  /** The text cannot be changed (the cursor and selection still move). */
  readOnly?: boolean;
  /**
   * Where the cursor is in the outline, outermost first, whenever that changes; `null` while
   * the file has no outline.
   */
  onPath?: (path: OutlineNode[] | null) => void;
}

export interface Editor {
  view: EditorView;
  sync: DocumentSync;
  /** Shows notes after the line the cursor is on, asked of `source`; `null` for none. */
  setLineNotes(source: LineNoteSource | null): void;
  /** Asks for the notes again. */
  refreshLineNotes(): void;
  /** Takes decoration layers from the core. */
  layers: DecorationLayers;
  /**
   * Replaces the grammar highlighting (empty for none). It is set aside while the structure
   * colors the text itself.
   */
  setHighlighting(extension: Extension): void;
  /** Applies the user's editor settings. */
  setOptions(options: EditorOptionsValues): void;
  /** Indents so from now on, whatever the options say; what is left out is as the text and they have it. */
  setIndentation(indentation: Indentation): void;
  /** How the file's language writes comments. */
  setComments(signs: CommentSigns): void;
  /** Gives the keys pressed in the text to a plugin's module; `null` takes them back. */
  setKeys(keys: { attach: AttachKeys; settings: Record<string, unknown>; host: KeysHost } | null): void;
  /**
   * Selects `[from, to)` of zero-based `line` (UTF-16 columns), centred on screen; false once
   * destroyed. With `name`, where that range does not hold it, the name's declaration instead.
   */
  reveal(line: number, from: number, to: number, name?: string): boolean;
  /**
   * Takes a structure answer from the core, when it is for the version the editor has
   * confirmed (or once it gets there); `message` words its diagnostics.
   */
  applyStructure(params: StructureParams, message: (diagnostic: StructureDiagnostic) => string): void;
  /** Takes an outline that came apart from the structure, as {@link applyStructure} takes that. */
  applyOutline(answer: OutlineAnswer): void;
  /** The outline the editor shows now, in positions of its current text. */
  outline(): OutlineNode[];
  /** Puts the cursor at `pos`, centred on screen. */
  goTo(pos: number): void;
  /**
   * Makes `edits` (UTF-16 of `version`) as one change and puts the cursor at `cursor` of the
   * text they make; false when the text is no longer at `version`.
   */
  applyEdits(version: number, edits: TextEdit[], cursor: number | null): boolean;
  /**
   * Puts the code of a live template (the editor's snippet syntax) in place of `from..to` of
   * `version`, with its fields to fill in; false when the text is no longer at `version`.
   */
  insertTemplate(version: number, from: number, to: number, template: string): boolean;
  /**
   * Runs an editor command: `expandSelection`, `shrinkSelection`, `toggleBreakpoint`, or a jump
   * from the cursor: `gotoDeclaration`, `gotoImplementation`, `gotoTypeDeclaration` or
   * `findUsages`; `rollbackChanges` (the changes on the selected lines), `nextChange`,
   * `previousChange`; or a hierarchy of what is at the cursor: `typeHierarchy`, `callHierarchy`.
   */
  run(command: string): boolean;
  /** Shows the file's bookmarks and gives them on the lines they were found on. */
  setBookmarks(list: readonly Bookmark[]): Bookmark[];
  /** Shows the file's breakpoints. */
  setBreakpoints(list: BreakpointSpec[]): void;
  /** Marks the line (1-based) where the debugged program stopped, or none. */
  setExecutionLine(line: number | null): void;
  /** Puts a plugin's annotations beside the lines; `null` takes them away. */
  setAnnotations(lines: AnnotationLine[] | null): void;
  /** Whether annotations are shown. */
  hasAnnotations(): boolean;
  /** Puts plugins' line markers in the gutter, shown and opened with `handlers`; `null`
   * takes them away. */
  setLineMarkers(markers: LineMarkerInfo[] | null, handlers?: LineMarkerHandlers): void;
  /** Marks the lines that can be run, with `handlers`; `null` takes the marks away. */
  setRunPlaces(places: RunPlace[] | null, handlers?: RunPlaceHandlers): void;
  /** Asks `setRunPlaces`’ handlers again how the marked lines last ended. */
  refreshRunResults(): void;
  /** Marks which lines a run went through, each kind with its title; `null` takes the marks away. */
  setCoverage(lines: CoverageLines | null, titles?: Record<keyof CoverageLines, string>): void;
  /** Marks the lines changed since `base` beside the line numbers, opening a change with
   * `handlers`; `null` takes the marks away. */
  setChangeBase(base: string | null, handlers?: ChangeHandlers): void;
  /** Marks what the AI agent changed since `base`, to accept or put back with `handlers`; `null`
   * takes the marks away. */
  setAgentBase(base: string | null, handlers?: AgentChangeHandlers): void;
  /** What the agent's changes are compared with, or `null` when none are marked. */
  agentBase(): string | null;
  /** Goes to the first of the agent's changes; false when none are marked. */
  showAgentChange(): boolean;
  /** Selects the first place that holds `text`, centred on screen; false without one. */
  revealText(text: string): boolean;
  /** Writes `text` over `old` at `from`; false when that is not there any more. */
  replaceText(from: number, old: string, text: string): boolean;
  /** Puts `change` back as the base had it. */
  rollbackChange(change: LineChange): boolean;
  destroy(): void;
}

/** Colors and metrics from the design tokens, so the editor follows the theme. */
export const theme = EditorView.theme({
  "&": {
    height: "100%",
    color: "var(--df-fg)",
    backgroundColor: "var(--df-surface)",
  },
  "&.cm-focused": { outline: "none" },
  ".cm-scroller": {
    fontFamily: "var(--font-mono)",
    lineHeight: "1.6",
  },
  ".cm-content": { caretColor: "var(--df-fg)", padding: "6px 0" },
  ".cm-cursor, .cm-dropCursor": { borderLeftColor: "var(--df-fg)" },
  "&.cm-focused > .cm-scroller > .cm-selectionLayer .cm-selectionBackground, .cm-selectionBackground, ::selection":
    { backgroundColor: "var(--df-primary-soft)" },
  ".cm-gutters": {
    backgroundColor: "var(--df-surface)",
    color: "var(--df-fg-subtle)",
    border: "none",
  },
  // Numbers, breakpoints and folding stay close to the code; problems show on the code itself.
  ".cm-lineNumbers .cm-gutterElement": { padding: "0 4px 0 16px" },
  ".cm-activeLine": { backgroundColor: "var(--df-hover)" },
  ".cm-activeLineGutter": { backgroundColor: "var(--df-hover)", color: "var(--df-fg-muted)" },
  "&.cm-focused .cm-matchingBracket": { backgroundColor: "var(--df-active)", outline: "1px solid var(--df-border-strong)" },
  ".cm-selectionMatch": { backgroundColor: "var(--df-active)" },
  ".cm-searchMatch": { backgroundColor: "var(--df-warning-soft)" },
  // Highlight styles, colored by the theme's syntax tokens.
  ".cm-df-hl-keyword, .cm-df-hl-modifier": { color: "var(--df-syntax-keyword)" },
  ".cm-df-hl-string, .cm-df-hl-regexp": { color: "var(--df-syntax-string)" },
  ".cm-df-hl-number, .cm-df-hl-constant": { color: "var(--df-syntax-number)" },
  ".cm-df-hl-comment": { color: "var(--df-syntax-comment)", fontStyle: "italic" },
  ".cm-df-hl-type, .cm-df-hl-class, .cm-df-hl-interface, .cm-df-hl-enum": { color: "var(--df-syntax-type)" },
  ".cm-df-hl-function, .cm-df-hl-method": { color: "var(--df-syntax-function)" },
  ".cm-df-hl-property, .cm-df-hl-field": { color: "var(--df-syntax-property)" },
  ".cm-df-hl-annotation, .cm-df-hl-decorator": { color: "var(--df-syntax-annotation)" },
  ".cm-df-hl-type-parameter": { color: "var(--df-syntax-type-parameter)" },
  ".cm-df-hl-parameter, .cm-df-hl-static": { fontStyle: "italic" },
  ".cm-df-hl-deprecated": { textDecoration: "line-through" },
  ".cm-df-hl-unused": { opacity: "0.6" },
  ".cm-lintRange-error": { backgroundImage: "none", textDecoration: "underline wavy var(--df-danger)", textUnderlineOffset: "3px" },
  ".cm-lintRange-warning": { backgroundImage: "none", textDecoration: "underline wavy var(--df-warning)", textUnderlineOffset: "3px" },
  ".cm-lintRange-info": { backgroundImage: "none", textDecoration: "underline dotted var(--df-info)", textUnderlineOffset: "3px" },
  ".cm-lintRange-hint": { backgroundImage: "none", textDecoration: "underline dotted var(--df-fg-subtle)", textUnderlineOffset: "3px" },
  ".cm-tooltip": { backgroundColor: "var(--df-elevated)", color: "var(--df-fg)", border: "none", borderRadius: "var(--df-radius-popover)", boxShadow: "var(--df-shadow-popover)" },
  ".cm-diagnostic": { padding: "6px 10px", borderLeftWidth: "3px", fontSize: "12px" },
  ".cm-diagnostic-error": { borderLeftColor: "var(--df-danger)" },
  ".cm-diagnostic-warning": { borderLeftColor: "var(--df-warning)" },
  ".cm-diagnostic-info": { borderLeftColor: "var(--df-info)" },
  ".cm-diagnosticSource": { color: "var(--df-fg-muted)" },
  ".cm-df-markdown": { padding: "6px 10px", fontSize: "12px", maxWidth: "560px", maxHeight: "320px", overflow: "auto" },
  ".cm-df-markdown p": { margin: "4px 0" },
  ".cm-df-markdown pre": {
    margin: "4px 0",
    fontFamily: "var(--font-mono)",
    whiteSpace: "pre-wrap",
    color: "var(--df-fg)",
  },
  ".cm-df-markdown code": { fontFamily: "var(--font-mono)", backgroundColor: "var(--df-active)", borderRadius: "3px", padding: "0 3px" },
  ".cm-df-markdown hr": { border: "none", borderTop: "1px solid var(--df-border)", margin: "6px 0" },
  ".cm-df-markdown ul, .cm-df-markdown ol": { margin: "4px 0", paddingLeft: "18px" },
  ".cm-df-markdown li": { margin: "2px 0" },
  ".cm-df-markdown h1, .cm-df-markdown h2, .cm-df-markdown h3, .cm-df-markdown h4, .cm-df-markdown h5, .cm-df-markdown h6": {
    fontSize: "12px",
    fontWeight: "600",
    margin: "6px 0 4px",
  },
  ".cm-df-markdown blockquote": { margin: "4px 0", paddingLeft: "10px", borderLeft: "2px solid var(--df-border)", color: "var(--df-fg-muted)" },
  ".cm-df-markdown table": { borderCollapse: "collapse", margin: "4px 0" },
  ".cm-df-markdown th, .cm-df-markdown td": { border: "1px solid var(--df-border)", padding: "2px 6px", textAlign: "left" },
  ".cm-df-markdown pre code": { padding: "0", backgroundColor: "transparent" },
  ".cm-df-markdown a": { color: "inherit", textDecoration: "underline dotted" },
  ".cm-df-markdown dt": { fontWeight: "600", marginTop: "6px" },
  ".cm-df-markdown dd": { margin: "2px 0 2px 16px" },
  ".cm-df-markdown dd > p, .cm-df-markdown dt > p, .cm-df-markdown li > p": { margin: "0" },
  ".cm-df-signatures": { padding: "4px 0", fontFamily: "var(--font-mono)", fontSize: "12px", maxWidth: "720px", maxHeight: "240px", overflow: "auto" },
  ".cm-df-signature": { padding: "1px 10px", whiteSpace: "pre-wrap", color: "var(--df-fg)" },
  ".cm-df-signature-active": { backgroundColor: "var(--df-hover)" },
  ".cm-df-ghost": { color: "var(--df-fg-subtle)", whiteSpace: "pre", pointerEvents: "none" },
  ".cm-df-edit-old": {
    textDecoration: "line-through",
    backgroundColor: "color-mix(in srgb, var(--df-danger) 18%, transparent)",
  },
  ".cm-df-edit-new": {
    whiteSpace: "pre",
    backgroundColor: "color-mix(in srgb, var(--df-success) 18%, transparent)",
    pointerEvents: "none",
  },
  ".cm-df-edit-hint": {
    marginLeft: "6px",
    padding: "0 4px",
    fontFamily: "var(--font-sans)",
    fontSize: "0.8em",
    color: "var(--df-fg-muted)",
    border: "1px solid var(--df-border)",
    borderRadius: "3px",
    pointerEvents: "none",
  },
  ".cm-df-signature-unfit": { color: "var(--df-fg-subtle)" },
  ".cm-df-signature-parameter": { fontWeight: "700", color: "var(--df-primary)" },
  ".cm-df-inlay": {
    fontFamily: "var(--font-sans)",
    fontSize: "0.85em",
    color: "var(--df-fg-subtle)",
    backgroundColor: "var(--df-hover)",
    borderRadius: "3px",
    padding: "0 3px",
    verticalAlign: "baseline",
  },
  ".cm-df-inlay-pad-left": { marginLeft: "4px" },
  ".cm-df-inlay-pad-right": { marginRight: "4px" },
  ".cm-df-definition-link": { textDecoration: "underline", color: "var(--df-primary)", cursor: "pointer" },
  ".cm-df-markdown a.cm-df-markdown-link": { color: "var(--df-primary)", textDecoration: "none", cursor: "pointer" },
  ".cm-df-markdown a.cm-df-markdown-link:hover": { textDecoration: "underline" },
  ".cm-tooltip.cm-tooltip-autocomplete > ul": { fontFamily: "var(--font-mono)", maxHeight: "16em" },
  ".cm-tooltip.cm-tooltip-autocomplete > ul > li": { padding: "2px 8px" },
  ".cm-tooltip-autocomplete ul li[aria-selected]": { backgroundColor: "var(--df-primary-soft)", color: "var(--df-fg)" },
  ".cm-completionDetail": { color: "var(--df-fg-muted)", fontStyle: "normal", marginLeft: "12px" },
  ".cm-completionMatchedText": { textDecoration: "none", color: "var(--df-primary)", fontWeight: "600" },
  ".cm-completionInfo": { padding: "0" },
  ".cm-df-matchingTag": { backgroundColor: "var(--df-active)", borderRadius: "2px" },
  ".cm-foldGutter .cm-gutterElement": { padding: "0 2px", color: "var(--df-fg-subtle)", cursor: "pointer" },
  ".cm-foldGutter .cm-gutterElement:hover": { color: "var(--df-fg)" },
  ".cm-foldPlaceholder": {
    backgroundColor: "var(--df-active)",
    color: "var(--df-fg-muted)",
    border: "none",
    borderRadius: "4px",
    padding: "0 4px",
    margin: "0 2px",
  },
  ".cm-panels": { backgroundColor: "var(--df-surface-2)", color: "var(--df-fg)", borderColor: "var(--df-border)" },
  ".cm-df-breakpoints .cm-gutterElement": {
    width: "14px",
    display: "flex",
    alignItems: "center",
    justifyContent: "center",
    position: "relative",
    cursor: "default",
  },
  ".cm-lineNumbers .cm-df-bookmark": { color: "var(--df-primary)", fontWeight: "700", boxShadow: "inset 2px 0 0 var(--df-primary)" },
  ".cm-df-breakpoint": {
    position: "absolute",
    width: "10px",
    height: "10px",
    borderRadius: "50%",
    backgroundColor: "var(--df-danger)",
  },
  ".cm-df-breakpoint-disabled": { backgroundColor: "transparent", border: "1.5px solid var(--df-danger)", opacity: "0.7" },
  ".cm-df-breakpoint-invalid": { backgroundColor: "var(--df-fg-subtle)" },
  ".cm-df-breakpoint-log": { borderRadius: "2px", transform: "rotate(45deg) scale(0.85)" },
  ".cm-df-breakpoint-conditional::after": {
    content: "''",
    position: "absolute",
    inset: "3px",
    borderRadius: "50%",
    backgroundColor: "var(--df-surface)",
  },
  ".cm-df-executionArrow": {
    position: "absolute",
    width: "0",
    height: "0",
    borderTop: "5px solid transparent",
    borderBottom: "5px solid transparent",
    borderLeft: "8px solid var(--df-warning)",
    zIndex: "1",
    filter: "drop-shadow(0 0 1px var(--df-surface))",
  },
  ".cm-df-executionLine": { backgroundColor: "var(--df-warning-soft)" },
});

/** The undo group of a transaction: typing and deleting group by pauses, the rest stands alone. */
function grouper(held: () => string | null): (transaction: Transaction) => string | null {
  let last = 0;
  let kind = "";
  let counter = 0;
  return (transaction) => {
    // A macro undoes as one, however long it is.
    const together = macroGroup() ?? held();
    if (together) return together;
    const now = Date.now();
    const current = transaction.isUserEvent("input.type")
      ? "input"
      : transaction.isUserEvent("delete")
        ? "delete"
        : null;
    if (current === null) {
      kind = "";
      return null;
    }
    if (current !== kind || now - last > GROUP_PAUSE_MS) counter += 1;
    kind = current;
    last = now;
    return `${current}:${counter}`;
  };
}

export function createEditor(parent: HTMLElement, options: EditorOptions): Editor {
  let shownOptions = options.options ?? DEFAULT_OPTIONS;
  const inText: Indentation = indentedWithTabs(options.text) ? { tabs: true } : {};
  let indentation = inText;
  let view: EditorView | undefined;
  const sync = new DocumentSync({
    me: options.me,
    version: options.version,
    channel: options.channel,
    onError: options.onError ?? (() => {}),
    view: {
      apply(changes: ChangeSet, origin: string) {
        view?.dispatch({ changes, annotations: [fromCore.of(true), coreOrigin.of(origin), Transaction.addToHistory.of(false)] });
      },
      reset(text: string) {
        if (!view) return;
        // Only what differs is replaced, so the cursor and the scroll stay where they are:
        // a whole replacement would move both to the top, after a jump had shown a place.
        const changes = textDifference(view.state.doc.toString(), text);
        if (!changes) return;
        view.dispatch({ changes, annotations: [fromCore.of(true), coreOrigin.of("reload")] });
      },
      length() {
        return view?.state.doc.length ?? 0;
      },
    },
  });
  const group = grouper(() => keysGroup(view));
  const noteSlot = new Compartment();
  const highlighting = new Compartment();
  const settings = new Compartment();
  const comments = new Compartment();
  const keys = new Compartment();
  let stopKeys: (() => void) | null = null;

  const extensions: Extension[] = [
    // A plugin's annotations, left of everything else in the gutter.
    annotations(),
    // The user's settings: font size, tabs, wrapping, line numbers (the first gutter).
    settings.of(optionExtensions(shownOptions, indentation)),
    // What can be run, right of the line numbers.
    runPlaces(),
    // Plugins' markers leading elsewhere, right of the line numbers.
    lineMarkers(),
    options.breakpoints ? breakpoints(options.breakpoints) : [],
    options.onBookmarks ? bookmarks(options.onBookmarks) : [],
    // Which lines a run went through.
    coverage(),
    // The lines changed since the file's base, nearest the text.
    changeMarkers(),
    agentChanges(),
    conflicts(options.readOnly ? null : (options.conflicts ?? null)),
    options.readOnly ? EditorState.readOnly.of(true) : [],
    decorations(),
    structure(),
    highlighting.of([]),
    comments.of([]),
    keys.of([]),
    highlightActiveLineGutter(),
    highlightSpecialChars(),
    drawSelection(),
    dropCursor(),
    EditorState.allowMultipleSelections.of(true),
    indentOnInput(),
    bracketMatching(),
    completionClosers(),
    closeBrackets(),
    rectangularSelection(),
    crosshairCursor(),
    highlightActiveLine(),
    highlightSelectionMatches(),
    searchBar(options.search),
    noteSlot.of([]),
    options.colors ? colorSource.of(options.colors) : [],
    macroRecorder(),
    options.language ? language(options.language, sync, options.onError ?? (() => {})) : [],
    options.inline && !options.readOnly ? inlineCompletion(options.inline, options.onError ?? (() => {})) : [],
    options.onPastePicture && !options.readOnly ? pastedPictures(options.onPastePicture, options.onError ?? (() => {})) : [],
    // Before the editor's own keys, and after a plugin's and those of an open list.
    options.onKey ? Prec.high(EditorView.domEventHandlers({ keydown: options.onKey })) : [],
    keymap.of([
      { key: "Mod-z", run: () => (noteUndo(), options.undo(), true), preventDefault: true },
      { key: "Mod-Shift-z", run: () => (options.redo(), true), preventDefault: true },
      { key: "Mod-y", run: () => (options.redo(), true), preventDefault: true },
      { key: "Mod-s", run: () => (options.save(), true), preventDefault: true },
      ...closeBracketsKeymap,
      ...foldKeymap,
      ...withoutWindowKeys([...searchKeymap, ...defaultKeymap]),
      indentWithTab,
    ]),
    theme,
    options.onPath ? pathListener(options.onPath) : [],
    EditorView.updateListener.of((update) => {
      for (const transaction of update.transactions) {
        if (transaction.docChanged && !transaction.annotation(fromCore)) {
          const undone = group(transaction);
          noteChange(transaction, undone);
          sync.local(transaction.changes, undone);
        }
      }
    }),
  ];

  view = new EditorView({
    parent,
    state: EditorState.create({ doc: options.text, extensions }),
  });

  const layers = new DecorationLayers(view, sync);
  /** A structure answer for a version the editor has not reached yet. */
  let waiting: { params: StructureParams; message: (d: StructureDiagnostic) => string } | null = null;
  /** The grammar highlighting, and whether the structure colors the text instead. */
  let grammar: Extension = [];
  let structureColors = false;
  const showAnswer = (params: StructureParams, message: (d: StructureDiagnostic) => string) => {
    if (!view) return;
    const shown = editorStructure(params, sync.unconfirmed());
    showStructure(view, params.outline ? shown : { ...shown, outline: currentStructure(view.state).outline });
    // The grammar colors the text until the structure first does; two would fight over it.
    if (structureColors !== (params.highlights !== null)) {
      structureColors = params.highlights !== null;
      view.dispatch({ effects: highlighting.reconfigure(structureColors ? [] : grammar) });
    }
    layers.apply({
      id: params.id,
      layer: "structure",
      version: params.version,
      highlights: highlightList(params.highlights),
      diagnostics: params.diagnostics.map((d) => ({
        from: d.from,
        to: d.to,
        severity: d.severity,
        message: message(d),
        source: null,
        code: d.key,
      })),
    });
  };
  let waitingOutline: OutlineAnswer | null = null;
  const applyOutline = (answer: OutlineAnswer) => {
    const decision = admission(answer.version, sync.version);
    waitingOutline = decision === "wait" ? answer : null;
    if (decision === "show" && view) showOutline(view, editorOutline(answer.outline, sync.unconfirmed()));
  };
  const stopWaitingOutline = sync.onVersion(() => {
    if (waitingOutline) applyOutline(waitingOutline);
  });
  const stopWaiting = sync.onVersion((version) => {
    if (!waiting) return;
    const decision = admission(waiting.params.version, version);
    if (decision === "wait") return;
    const { params, message } = waiting;
    waiting = null;
    if (decision === "show") showAnswer(params, message);
  });
  return {
    view,
    sync,
    layers,
    setOptions(values) {
      shownOptions = values;
      view?.dispatch({ effects: settings.reconfigure(optionExtensions(values, indentation)) });
    },
    setIndentation(wanted) {
      const next = { ...inText, ...wanted };
      if (next.tabs === indentation.tabs && next.size === indentation.size && next.tabWidth === indentation.tabWidth) return;
      indentation = next;
      view?.dispatch({ effects: settings.reconfigure(optionExtensions(shownOptions, indentation)) });
    },
    setComments(signs) {
      view?.dispatch({ effects: comments.reconfigure(commentSigns(signs)) });
    },
    setKeys(wanted) {
      if (!view) return;
      stopKeys?.();
      stopKeys = null;
      const made = wanted && keysFor(view, wanted.attach, wanted.settings, wanted.host, options.onError ?? (() => {}));
      view.dispatch({ effects: keys.reconfigure(made ? made.extension : []) });
      if (!made) return;
      stopKeys = made.stop;
      made.start();
    },
    setHighlighting(extension) {
      grammar = extension;
      if (!structureColors) view?.dispatch({ effects: highlighting.reconfigure(extension) });
    },
    reveal(line, from, to, name) {
      if (!view) return false;
      const { doc } = view.state;
      const target = doc.line(Math.min(Math.max(line + 1, 1), doc.lines));
      let anchor = Math.min(target.from + from, target.to);
      let head = Math.min(target.from + to, target.to);
      if (name && !doc.sliceString(anchor, Math.max(head, anchor + name.length)).includes(name)) {
        const declared = declarationOf(doc.toString(), name);
        if (declared) [anchor, head] = declared;
      }
      view.dispatch({ selection: { anchor, head }, effects: EditorView.scrollIntoView(anchor, { y: "center" }) });
      view.focus();
      return true;
    },
    applyStructure(params, message) {
      const decision = admission(params.version, sync.version);
      waiting = decision === "wait" ? { params, message } : null;
      if (decision === "show") showAnswer(params, message);
    },
    applyOutline,
    outline() {
      return view ? currentStructure(view.state).outline : [];
    },
    goTo(pos) {
      if (!view) return;
      const anchor = Math.min(Math.max(pos, 0), view.state.doc.length);
      view.dispatch({ selection: { anchor }, effects: EditorView.scrollIntoView(anchor, { y: "center" }) });
      view.focus();
    },
    applyEdits(version, edits, cursor) {
      if (!view || sync.version !== version) return false;
      const changes = view.state.changes(edits.map(({ from, to, insert }) => ({ from, to, insert })));
      const anchor =
        cursor === null ? changes.mapPos(view.state.selection.main.head) : Math.min(Math.max(cursor, 0), changes.newLength);
      view.dispatch({
        changes,
        selection: { anchor },
        effects: EditorView.scrollIntoView(anchor, { y: "nearest" }),
        userEvent: "input.generate",
      });
      view.focus();
      return true;
    },
    insertTemplate(version, from, to, template) {
      if (!view || sync.version !== version) return false;
      view.focus();
      snippet(template)(view, null, from, to);
      return true;
    },
    run(command) {
      if (!view) return false;
      if (command === "expandSelection" || command === "shrinkSelection") {
        noteCommand(command);
        return command === "expandSelection" ? expandSelection(view) : shrinkSelection(view);
      }
      if (isLineCommand(command)) {
        noteCommand(command);
        return runLineCommand(view, command);
      }
      const searched = runSearchCommand(view, command);
      if (searched !== null) return searched;
      if (command === "toggleBreakpoint") return toggleBreakpoint(view);
      if (command === "toggleBookmark") return toggleBookmark(view);
      if (command === "rollbackChanges") return rollbackSelected(view);
      if (command === "nextChange") return gotoChange(view, true);
      if (command === "previousChange") return gotoChange(view, false);
      if (command === "parameterInfo" && options.language) {
        void showSignatures(view, signatureSource(options.language, () => settled(sync))).catch(
          options.onError ?? (() => {}),
        );
        return true;
      }
      if (command === "refreshInlayHints") {
        view.dispatch({ effects: refreshInlayHints.of(null) });
        return true;
      }
      if (command === "quickDocumentation" && options.language) {
        void showDocumentation(view, options.language, sync, view.state.selection.main.head).catch(
          options.onError ?? (() => {}),
        );
        return true;
      }
      const hierarchy = HIERARCHIES[command];
      if (hierarchy && options.language) {
        void showHierarchyAt(hierarchy, view, options.language, sync, view.state.selection.main.head).catch(
          options.onError ?? (() => {}),
        );
        return true;
      }
      const kind = JUMPS[command];
      if (kind && options.language) {
        void goToPlace(kind, view, options.language, sync, view.state.selection.main.head).catch(options.onError ?? (() => {}));
        return true;
      }
      return false;
    },
    setBookmarks(list) {
      if (!view) return [...list];
      if (!sameBookmarks(currentBookmarks(view.state), list)) view.dispatch({ effects: setBookmarks.of(list) });
      return currentBookmarks(view.state);
    },
    setBreakpoints(list) {
      view?.dispatch({ effects: setBreakpoints.of(list) });
    },
    setExecutionLine(line) {
      view?.dispatch({ effects: setExecutionLine.of(line) });
    },
    setAnnotations(lines) {
      view?.dispatch({ effects: setAnnotations.of(lines) });
    },
    setLineNotes(source) {
      const notes = source ? lineNotes(source, options.onError ?? (() => {})) : [];
      view?.dispatch({ effects: noteSlot.reconfigure(notes) });
    },
    refreshLineNotes() {
      view?.dispatch({ effects: refreshLineNotes.of(null) });
    },
    hasAnnotations() {
      return view ? hasAnnotations(view) : false;
    },
    setLineMarkers(markers, handlers) {
      view?.dispatch({ effects: setLineMarkers.of(markers && handlers ? { markers, handlers } : null) });
    },
    setRunPlaces(places, handlers) {
      view?.dispatch({ effects: setRunPlaces.of(places && handlers ? { places, handlers } : null) });
    },
    refreshRunResults() {
      view?.dispatch({ effects: refreshRunResults.of(null) });
    },
    setCoverage(lines, titles) {
      view?.dispatch({ effects: setCoverage.of(lines && titles ? { lines, titles } : null) });
    },
    setChangeBase(base, handlers) {
      view?.dispatch({ effects: setChangeBase.of(base !== null && handlers ? { base, handlers } : null) });
    },
    setAgentBase(base, handlers) {
      view?.dispatch({ effects: setAgentBase.of(base !== null && handlers ? { base, handlers } : null) });
    },
    agentBase() {
      return view ? agentBase(view.state) : null;
    },
    showAgentChange() {
      const first = view && agentChangesOf(view.state)[0];
      if (!view || !first) return false;
      const { doc } = view.state;
      const pos = doc.line(Math.min(first.from + 1, doc.lines)).from;
      view.dispatch({ selection: { anchor: pos }, effects: EditorView.scrollIntoView(pos, { y: "center" }) });
      view.focus();
      return true;
    },
    revealText(text) {
      const wanted = text.replace(/\r\n/g, "\n");
      const anchor = view && wanted ? view.state.doc.toString().indexOf(wanted) : -1;
      if (!view || anchor < 0) return false;
      view.dispatch({
        selection: { anchor, head: anchor + wanted.length },
        effects: EditorView.scrollIntoView(anchor, { y: "center" }),
      });
      view.focus();
      return true;
    },
    replaceText(from, old, text) {
      if (!view || view.state.sliceDoc(from, from + old.length) !== old) return false;
      view.dispatch({ changes: { from, to: from + old.length, insert: text }, userEvent: "input.replace" });
      return true;
    },
    rollbackChange(change) {
      return view ? rollbackChanges(view, [change]) : false;
    },
    destroy() {
      stopWaiting();
      stopWaitingOutline();
      stopKeys?.();
      layers.dispose();
      sync.dispose();
      view?.destroy();
      view = undefined;
    },
  };
}
