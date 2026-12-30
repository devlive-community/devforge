// The code editor: a CodeMirror view over a document the core owns.

export { DocumentSync, fromChanges, toChanges } from "./sync.ts";
export { PlainText, type PlainTextOptions } from "./plainText.ts";
export type {
  ChangedParams,
  Change,
  DocumentInfo,
  DocumentView,
  SyncChannel,
  SyncView,
  TextFormat,
} from "./sync.ts";
export {
  DEFAULT_OPTIONS,
  createEditor,
  optionExtensions,
  type Indentation,
  type Editor,
  type EditorOptions,
  type EditorOptionsValues,
} from "./editor.ts";
export {
  NO_LANGUAGE,
  completionResult,
  completionType,
  goToDefinition,
  goToPlace,
  language,
  markdownElement,
  HEADING_PREFIX,
  documentMarkdownHtml,
  modelMarkdownHtml,
  settled,
  showHierarchyAt,
} from "./language.ts";
export type {
  CompletionItem,
  Completions,
  HierarchyDirection,
  HierarchyItem,
  HierarchyKind,
  HoverAnswer,
  LanguageInfo,
  LanguageProvider,
  PlaceKind,
  Target,
  TextEdit,
} from "./language.ts";
export type { InlayHint } from "./inlay.ts";
export type { SearchTexts } from "./searchBar.ts";
export { colorPlaces, formatColor, parseColor, writeColor, type Color, type ColorForm, type FoundColor } from "./colors.ts";
export {
  acceptInlineSuggestion,
  inlineSuggestion,
  nextEdit,
  rejectInlineSuggestion,
  takeNextEdit,
  type InlineSource,
  type NextEdit,
  type Suggested,
} from "./inlineCompletion.ts";
export type { TemplateItem, TemplateProvider, TemplatesAt } from "./templates.ts";
export type { Signature, SignatureHelpAnswer } from "./signature.ts";
export { DecorationLayers, highlightClass, mapLayer } from "./decorations.ts";
export type { Bookmark } from "./bookmarks.ts";
export {
  breakpointKind,
  breakpoints,
  currentBreakpoints,
  setBreakpoints,
  setExecutionLine,
  toggleBreakpoint,
  toggleLine,
} from "./breakpoints.ts";
export type {
  BreakpointOptions,
  BreakpointSetting,
  BreakpointSpec,
} from "./breakpoints.ts";
export type {
  Diagnostic,
  Highlight,
  LayerParams,
  Severity,
} from "./decorations.ts";
export { textmateHighlighting } from "./textmate/highlight.ts";
export { styleOf } from "./textmate/styles.ts";
export { LineState, Registry, sameState } from "./textmate/tokenizer.ts";
export type { RawGrammar, RawRule, Token } from "./textmate/tokenizer.ts";
export {
  currentStructure,
  editorStructure,
  expandSelection,
  foldAt,
  grow,
  mapStructure,
  outlinePath,
  pairAt,
  placeOf,
  shrinkSelection,
  structure,
} from "./structure.ts";
export type {
  EditorStructure,
  OutlineAnswer,
  OutlineNode,
  Pair,
  Span,
  StructureDiagnostic,
  StructureParams,
  StyleSpans,
} from "./structure.ts";
export { createCodeField, type CodeField, type CodeFieldOptions, type FieldCompletion, type FieldProblem } from "./codeField.ts";
export { displayPath } from "./markdown.ts";
export { MOST_PICTURED, drawCode, picturedCode, type PicturedCode, type PictureOptions } from "./codePicture.ts";
export { performInEditor, type EditorRole } from "./roles.ts";
export { problemsAt, type ProblemAt } from "./problems.ts";
export { createDiffView, type DiffView } from "./diffView.ts";
export type { AnnotationLine } from "./annotations.ts";
export type { CoverageLines } from "./coverage.ts";
export type { RunPlace, RunPlaceHandlers, RunResult } from "./runPlaces.ts";
export type { LineMarkerHandlers, LineMarkerInfo } from "./lineMarkers.ts";
export type { AgentChangeHandlers } from "./agentChanges.ts";
export type { ChangeHandlers } from "./changeMarkers.ts";
export { baseLines, lineChanges, rollback, staged, type ChangeKind, type LineChange } from "./lineChanges.ts";
export {
  createMergeEditor,
  type MergeChoice,
  type MergeEditor,
  type MergeLabels,
  type MergeTexts,
} from "./mergeEditor.ts";
export { diffLines, merge3, splitLines, type Region } from "./merge3.ts";
export type { CommentSigns } from "./lines.ts";
export type { AttachKeys, KeysEditor, KeysHandler, KeysHost, KeysShown } from "./keys.ts";
export { MOST_TIMES, macroRecording, playMacro, startMacro, stopMacro, type MacroStep } from "./macro.ts";
export { symbolLook, symbolParts } from "./symbolIcon.ts";
