import {
  NO_LANGUAGE,
  baseLines,
  createEditor,
  type SearchTexts,
  problemsAt,
  staged,
  settled,
  textmateHighlighting,
  type AnnotationLine,
  type ChangeHandlers,
  type LineMarkerHandlers,
  type LineMarkerInfo,
  type CoverageLines,
  type RunPlace,
  type RunPlaceHandlers,
  type Completions,
  type DocumentInfo,
  type CommentSigns,
  type Indentation,
  type DocumentView,
  type HierarchyItem,
  type HoverAnswer,
  type InlayHint,
  type SignatureHelpAnswer,
  type LanguageInfo,
  type OutlineAnswer,
  type OutlineNode,
  type StructureParams,
  colorPlaces,
  placeOf,
  playMacro,
  type TextEdit,
  type Target,
  type TemplatesAt,
} from "@devforge/editor";
import { cn, toast } from "@devforge/ui";
import i18next from "../i18n.ts";
import { useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";

import { core, follow } from "../dfp.ts";
import { errorText } from "../errors.ts";
import { loadNamespaces, pluginText } from "../i18n.ts";
import { Breadcrumbs } from "./Breadcrumbs.tsx";
import { kindOf } from "./fileKinds.ts";
import { showCodePicture } from "../codePicture/CodePicture.tsx";
import { mayTakeFocus } from "./focus.ts";
import { grammarFor } from "./grammars.ts";
import type { Tab } from "./layout.ts";
import { whileSaving } from "./saving.ts";
import { windowKey } from "../keymap/connect.ts";
import { MarkdownPreview } from "../markdown/MarkdownPreview.tsx";
import { isMarkdown, pictureMarkdown } from "../markdown/paths.ts";
import { savePicture } from "../markdown/pictures.ts";
import { BlockPreview } from "../preview/BlockPreview.tsx";
import { DrawingPreview } from "../preview/DrawingPreview.tsx";
import { PreviewPanel } from "../preview/PreviewPanel.tsx";
import { kindLayouts, type PreviewLayout } from "../preview/layoutModel.ts";
import { PREVIEWS, endPeek, peekAtText, previewLayout, setPreviewLayout, togglePreview, usePreviewLayout } from "../preview/layouts.ts";
import { usePreviewKind } from "../preview/usePreviewKind.ts";
import { TablePreview } from "../preview/TablePreview.tsx";
import { editorOptions, saveSetting, useSettings } from "../settings/store.ts";
import {
  type Breakpoint,
  setFileBreakpoints,
  useDebug,
} from "../debug/store.ts";
import {
  attachCommands,
  attachEditor,
  closeTab,
  documentCall,
  editorSource,
  loadDecorations,
  openFile,
  useEditor,
} from "./store.ts";
import { choosePlace } from "./PlacePicker.tsx";
import { markAgentChanges } from "../ai/agentChanges.ts";
import { closeChange, showChange } from "./ChangePopup.tsx";
import { closeColor, pickColor } from "./ColorPopup.tsx";
import { chooseGeneration, chooseRow } from "./GenerateChooser.tsx";
import { refactor, type ChangeSet } from "../refactor/store.ts";
import { onCoverage } from "../run/coverageStore.ts";
import type { RunMode } from "../run/model.ts";
import { onResults, resultAt, runAt } from "../run/store.ts";
import { editorEntries } from "../run/treeItems.ts";
import { openContextMenu, openMenu } from "../chrome/contextMenu.tsx";
import { askExtract, chooseExpression, type ExtractChoice, type ExtractKind, type ExtractTarget } from "./ExtractDialog.tsx";
import { askInline, type InlineSubject } from "./InlineDialog.tsx";
import { askMembers, type MembersSubject } from "./MembersDialog.tsx";
import { askMove, type MoveSubject } from "./MoveDialog.tsx";
import { chooseQuickFix, type QuickFix } from "./QuickFixMenu.tsx";
import { askInstruction } from "../ai/EditPrompt.tsx";
import { explainSelection, generateTests, rewrite } from "../ai/edit.ts";
import { workspace as aiWorkspace } from "../ai/store.ts";
import { picture } from "../files/fileIcons.ts";
import { askSafeDelete, type DeleteSubject } from "./SafeDeleteDialog.tsx";
import { askSignature, type MethodSignature } from "./SignatureDialog.tsx";
import { askRename } from "./RenameBox.tsx";
import type { GenerateAction } from "./generateRows.ts";
import { showHierarchy } from "./HierarchyView.tsx";
import { followKeys } from "./editorKeys.ts";
import { attachRevealer, flushReveal } from "./reveals.ts";
import { nothingFound } from "./nothingFound.ts";
import { bookmarksOf, setFileBookmarks, useVisited } from "../visited/store.ts";

/** How long saving and closing wait for typing to reach the core. */
const SEND_MS = 10_000;
/** How long the text rests before its structure is asked for again. */
const STRUCTURE_PAUSE_MS = 300;
/** How often, and after how long, an outline a language server did not give is asked for again. */
const OUTLINE_TRIES = 3;
const OUTLINE_RETRY_MS = 2_000;
/** How long the text rests before plugins' line markers are asked for again. */
const MARKERS_PAUSE_MS = 800;
/** How long the base of a file waits after what may have changed it. */
const BASE_PAUSE_MS = 400;

/** Shows `target` in an editor, its name selected. */
function showTarget(target: Target, name?: string): void {
  const { start, end } = target.range;
  const to = end.line === start.line ? end.character : start.character;
  const reveal = { line: start.line, from: start.character, to, ...(name ? { name } : {}) };
  void openFile(target.path, { reveal });
}

/** What a breakpoint's mark says when pointed at. */
function describeBreakpoint(spec: Breakpoint): string {
  const lines: string[] = [];
  if (spec.verified === false)
    lines.push(spec.message ?? i18next.t("debug.breakpoints.unverified"));
  if (!spec.enabled) lines.push(i18next.t("debug.breakpoints.disabled"));
  if (spec.condition)
    lines.push(
      i18next.t("debug.breakpoints.when", { condition: spec.condition }),
    );
  if (spec.logMessage)
    lines.push(
      i18next.t("debug.breakpoints.logs", { message: spec.logMessage }),
    );
  return lines.join("\n");
}

/** The ways to show the file (its source, its bytecode...), when there are several: the one shown marked. */
function Views({ views, current }: { views: DocumentView[]; current: string }) {
  // Their titles are messages of plugins that may have shown nothing before.
  useTranslation();
  const plugins = [...new Set(views.map((view) => view.plugin))].join(" ");
  useEffect(() => {
    if (plugins === "") return;
    void (async () => {
      const client = await core();
      if (client) await loadNamespaces(client, plugins.split(" "));
    })().catch(() => undefined);
  }, [plugins]);
  if (views.length < 2) return null;
  return (
    <div
      role="tablist"
      className="flex h-7 shrink-0 items-end gap-1 border-b border-border px-2"
    >
      {views.map((view) => {
        const selected = view.path === current;
        return (
          <button
            key={view.path}
            type="button"
            role="tab"
            aria-selected={selected}
            onClick={() => {
              if (!selected) void openFile(view.path);
            }}
            className={cn(
              "-mb-px inline-flex h-6 cursor-default items-center border-b-2 px-2 text-xs outline-none transition-colors duration-150 focus-visible:ring-2 focus-visible:ring-ring",
              selected
                ? "border-primary text-fg"
                : "border-transparent text-fg-muted hover:text-fg",
            )}
          >
            {pluginText(view.plugin, view.title)}
          </button>
        );
      })}
    </div>
  );
}

/** Tabs whose editor was created before: if one is created again, its text may be stale. */
const shownBefore = new Set<string>();

/** Commands that need no text on screen: a preview shown alone stays so. */
const WITHOUT_TEXT: ReadonlySet<string> = new Set(["save", "undo", "redo", "reformatCode"]);

/** The commands that choose where the preview is shown. */
const PREVIEW_COMMANDS: Partial<Record<string, PreviewLayout>> = {
  previewEditor: "editor",
  previewBeside: "beside",
  previewBelow: "below",
  previewOnly: "only",
};

/** The words of the editor's bar that finds and replaces. */
function searchTexts(): SearchTexts {
  const t = (key: Exclude<keyof SearchTexts, "count">) => i18next.t(`editor.search.${key}`);
  return {
    find: t("find"),
    replace: t("replace"),
    matchCase: t("matchCase"),
    words: t("words"),
    regexp: t("regexp"),
    previous: t("previous"),
    next: t("next"),
    selectAll: t("selectAll"),
    replaceOne: t("replaceOne"),
    replaceAll: t("replaceAll"),
    toggleReplace: t("toggleReplace"),
    close: t("close"),
    none: t("none"),
    invalid: t("invalid"),
    count: (at, of, more) => i18next.t(at > 0 ? "editor.search.at" : "editor.search.count", { at, of: more ? `${of}+` : `${of}` }),
    gotoLine: t("gotoLine"),
    go: t("go"),
  };
}

/** A CodeMirror editor for one tab, kept in step with the core. Hidden tabs stay mounted. */
export function EditorPane({
  tab,
  visible,
  focus,
}: {
  tab: Tab;
  visible: boolean;
  focus: boolean;
}) {
  const host = useRef<HTMLDivElement>(null);
  const editor = useRef<ReturnType<typeof createEditor> | null>(null);
  // Read by the editor's revealer, which outlives renders: a hidden editor cannot scroll.
  const shown = useRef(visible);
  shown.current = visible;
  // Where the cursor is in the file's outline; `null` while the file has none.
  const [path, setPath] = useState<OutlineNode[] | null>(null);
  // The editor as the preview needs it, once it is there.
  const [shownEditor, setShownEditor] = useState<ReturnType<typeof createEditor> | null>(null);
  const kind = usePreviewKind(tab.document.path);
  const chosen = usePreviewLayout(tab.document.path);
  const layout = kind ? chosen : "editor";
  const alone = layout === "only";
  // The menu's command runs in what was set up when the editor was made.
  const kindNow = useRef(kind);
  kindNow.current = kind;
  /** Carries out `command` if it is about the preview. */
  const previewCommand = (command: string): boolean => {
    const wanted = PREVIEW_COMMANDS[command];
    const toggle = command === "previewMarkdown";
    const setDefault = command === "previewDefault";
    if (!wanted && !toggle && !setDefault) return false;
    const file = tab.document.path;
    if (!kindNow.current) toast({ title: i18next.t("editor.preview.none") });
    else if (wanted) setPreviewLayout(file, wanted);
    else if (toggle) togglePreview(file);
    else {
      const now = previewLayout(file);
      const kinds = kindLayouts(useSettings.getState().values[PREVIEWS]);
      saveSetting(PREVIEWS, { ...kinds, [kindOf(file)]: now }).then(
        () => toast({ title: i18next.t("editor.preview.isDefault", { kind: kindOf(file), layout: i18next.t(`editor.preview.${now}`) }) }),
        (reason: unknown) => toast({ title: errorText(reason), tone: "danger" }),
      );
    }
    return true;
  };
  const showText = () => {
    if (kindNow.current) peekAtText(tab.document.path);
  };

  useEffect(() => {
    const parent = host.current;
    if (!parent) return;
    const { id } = tab.document;
    const source = editorSource(tab);
    const call = async <T,>(
      method: string,
      params: Record<string, unknown>,
    ) => {
      const client = await core();
      if (!client) throw new Error("no core");
      return client.request<T>(method, { id, ...params });
    };
    // What the document's language servers can do, asked again when the core says it changed.
    let info: LanguageInfo = NO_LANGUAGE;
    // The abbreviations of the file's live templates, which Tab expands.
    let templateWords: ReadonlySet<string> = new Set();
    const loadTemplates = () =>
      void call<string[]>("templates/abbreviations", {}).then(
        (words) => {
          templateWords = new Set(words);
        },
        (reason: unknown) => console.warn("templates/abbreviations", reason),
      );
    /** The templates `method` answers for `version`, with their descriptions in words. */
    const askTemplates = async (method: string, version: number, params: Record<string, unknown>): Promise<TemplatesAt> => {
      const answer = await call<{
        version: number;
        from: number;
        to: number;
        // Without a plugin the template is the user's, and so are its words.
        items: { abbreviation: string; description: string; plugin: string | null; snippet: string }[];
      }>(method, params);
      if (answer.version !== version) return { ...answer, items: [] };
      const client = await core();
      const plugins = [...new Set(answer.items.flatMap((item) => (item.plugin ? [item.plugin] : [])))];
      if (client && plugins.length > 0) await loadNamespaces(client, plugins);
      return {
        ...answer,
        items: answer.items.map((item) => ({
          abbreviation: item.abbreviation,
          description: item.plugin ? pluginText(item.plugin, item.description) : item.description,
          snippet: item.snippet,
        })),
      };
    };
    const templatesAt = (version: number, offset: number, exact: boolean) => askTemplates("templates/at", version, { offset, exact });
    const loadInfo = () =>
      void call<LanguageInfo>("language/info", {}).then(
        (answer) => {
          // Servers that came or went may say what the file declares.
          const outlined = info.outline !== answer.outline;
          info = answer;
          if (outlined) askStructure();
          // Hints the language could not give before.
          created.run("refreshInlayHints");
        },
        (reason: unknown) => console.warn("language/info", reason),
      );
    // What was typed just before belongs to what is undone or saved: it reaches the core first.
    const history = (which: "undo" | "redo") =>
      void settled(created.sync, SEND_MS).then(() => documentCall(`document/${which}`, id));
    const save = () => void whileSaving(settled(created.sync, SEND_MS).then(() => documentCall("document/save", id)));
    const places = colorPlaces(tab.document.path);
    const created = createEditor(parent, {
      colors: places
        ? {
            places,
            label: (text) => i18next.t("editor.color.change", { color: text }),
            onPick: (found, anchor) => pickColor({ found, anchor, replace: (from, old, text) => created.replaceText(from, old, text) }),
          }
        : undefined,
      me: source,
      options: editorOptions(useSettings.getState().values),
      text: tab.document.text,
      version: tab.document.version,
      readOnly: tab.document.readonly,
      channel: {
        edit: (version, changes, group) =>
          call<{ version: number }>("document/edit", {
            version,
            changes,
            group,
            source,
          }),
        get: () => call<DocumentInfo>("document/get", {}),
      },
      undo: () => history("undo"),
      redo: () => history("redo"),
      save,
      onError: (reason) => toast({ title: errorText(reason), tone: "danger" }),
      onPath: setPath,
      onKey: windowKey,
      onPastePicture: isMarkdown(tab.document.path)
        ? async (picture, selected) => {
            const path = await savePicture(tab.document.path, picture);
            return path === null ? null : pictureMarkdown(path, selected);
          }
        : undefined,
      inline: {
        enabled: () => useSettings.getState().values["editor.inlineSuggestions"] !== false,
        settled: () => settled(created.sync),
        version: () => created.sync.version,
        ask: async (version, offset, signal) => {
          // One at a time for this editor: a newer request replaces the one before it.
          const request = `${source}:${id}`;
          const cancel = () => void call("inline/cancel", { request }).catch(() => {});
          signal.addEventListener("abort", cancel, { once: true });
          try {
            const answer = await call<{
              text: string;
              plugin: string;
              range?: { start: number; end: number };
            } | null>("inline/complete", {
              version,
              offset,
              request,
              workspace: aiWorkspace(),
            });
            if (!answer) return null;
            return answer.range
              ? { text: answer.text, from: answer.range.start, to: answer.range.end }
              : { text: answer.text };
          } finally {
            signal.removeEventListener("abort", cancel);
          }
        },
      },
      breakpoints: {
        onChange: (list) => setFileBreakpoints(tab.document.path, list),
        describe: describeBreakpoint,
      },
      onBookmarks: (list) => setFileBookmarks(tab.document.path, list),
      search: searchTexts(),
      conflicts: {
        conflict: i18next.t("editor.conflict.title"),
        ours: i18next.t("editor.conflict.ours"),
        theirs: i18next.t("editor.conflict.theirs"),
        both: i18next.t("editor.conflict.both"),
      },
      language: {
        info: () => info,
        templates: { words: () => templateWords, at: templatesAt },
        completion: (version, offset, trigger) =>
          call<Completions>("language/completion", {
            version,
            offset,
            trigger,
          }),
        hover: (version, offset) =>
          call<HoverAnswer | null>("language/hover", { version, offset }),
        signatureHelp: (version, offset, trigger) =>
          call<{ help: SignatureHelpAnswer | null }>("language/signatureHelp", {
            version,
            offset,
            trigger,
          }).then((answer) => answer.help),
        inlayHints: (version, from, to) =>
          call<{ hints: InlayHint[] }>("language/inlayHints", {
            version,
            from,
            to,
          }).then((answer) => answer.hints),
        definition: (version, offset) =>
          call<Target[]>("language/definition", { version, offset }),
        implementation: (version, offset) =>
          call<Target[]>("language/implementation", { version, offset }),
        typeDefinition: (version, offset) =>
          call<Target[]>("language/typeDefinition", { version, offset }),
        references: (version, offset) =>
          call<Target[]>("language/references", { version, offset }),
        hierarchy: (version, offset, kind) =>
          call<HierarchyItem[]>("language/hierarchy", { version, offset, kind }),
        hierarchyChildren: (kind, direction, item) =>
          call<HierarchyItem[]>("language/hierarchyChildren", {
            kind,
            direction,
            provider: item.provider,
            data: item.data,
          }),
        filePicture: (name, folder) => picture(name, folder, false),
        showHierarchy: (kind, items) =>
          showHierarchy(
            kind,
            items,
            (direction, item) =>
              call<HierarchyItem[]>("language/hierarchyChildren", {
                kind,
                direction,
                provider: item.provider,
                data: item.data,
              }),
            showTarget,
          ),
        open: showTarget,
        choose: (targets, kind) => choosePlace(targets, kind, showTarget),
        none: (kind) =>
          void call<LanguageInfo>("language/info", {}).then(
            (now) => nothingFound(kind, now),
            () => nothingFound(kind, info),
          ),
      },
    });
    const indent = () =>
      void call<{ indentation: Indentation; comments: CommentSigns }>("language/indentation", { path: tab.document.path }).then(
        ({ indentation, comments }) => {
          if (editor.current !== created) return;
          created.setIndentation(indentation);
          created.setComments(comments);
        },
        (reason: unknown) => console.warn("language/indentation", reason),
      );
    editor.current = created;
    indent();
    const stopIndentation = follow("language/indentationChanged", indent);
    // The file's breakpoints and the line the debugged program stopped on, as they change.
    const showDebug = (
      state: ReturnType<typeof useDebug.getState>,
      previous?: ReturnType<typeof useDebug.getState>,
    ) => {
      const path = tab.document.path;
      if (state.breakpoints[path] !== previous?.breakpoints[path]) {
        created.setBreakpoints(state.breakpoints[path] ?? []);
      }
      if (state.location !== previous?.location) {
        created.setExecutionLine(
          state.location?.path === path ? state.location.line : null,
        );
      }
    };
    showDebug(useDebug.getState());
    const stopDebug = useDebug.subscribe(showDebug);
    // The file's bookmarks; those found on other lines, as the file changed elsewhere, are kept there.
    let bookmarked: ReturnType<typeof bookmarksOf> | undefined;
    const showBookmarks = () => {
      const list = bookmarksOf(tab.document.path);
      if (list === bookmarked) return;
      bookmarked = list;
      const found = created.setBookmarks(list);
      if (found.length !== list.length || found.some(({ line }, i) => line !== list[i]?.line)) setFileBookmarks(tab.document.path, found);
    };
    showBookmarks();
    const stopBookmarks = useVisited.subscribe(showBookmarks);
    const detach = attachEditor(id, {
      sync: created.sync,
      layers: created.layers,
      languageChanged: () => {
        loadInfo();
        loadTemplates();
      },
    });
    loadInfo();
    loadTemplates();
    // The user's own templates, changed on the settings page.
    let stopTemplates: (() => void) | undefined;
    let templatesWanted = true;
    void core()?.then((client) => {
      if (!templatesWanted) return;
      stopTemplates = client.subscribe("settings/changed", (params) => {
        const keys = (params as { keys?: string[] } | null)?.keys ?? [];
        if (keys.includes("templates.custom")) loadTemplates();
      });
    });
    const detachRevealer = attachRevealer(tab.key, ({ line, from, to, name, text }) => {
      if (!shown.current) return false;
      showText();
      if (text && created.revealText(text)) return true;
      return created.reveal(line, from, to, name);
    });
    void loadDecorations(id, created.layers);
    // The file's formatter rewrites it in the core; the editor gets the change like any other.
    const reformat = async () => {
      try {
        const client = await core();
        if (!client) return;
        const answer = await client.request<{
          changed: boolean;
          plugin: string | null;
          reason: string | null;
        }>("format/document", { id });
        if (!answer.plugin) {
          toast({ title: i18next.t("editor.noFormatter") });
        } else if (answer.reason) {
          await loadNamespaces(client, [answer.plugin]);
          toast({
            title: pluginText(answer.plugin, answer.reason),
            tone: "warning",
          });
        } else if (!answer.changed) {
          toast({ title: i18next.t("editor.formatted") });
        }
      } catch (reason) {
        toast({ title: errorText(reason), tone: "danger" });
      }
    };
    // Window > Annotate: a plugin's annotations beside the lines (the first annotator of the
    // file's), or away again when they are shown.
    const annotate = async () => {
      if (created.hasAnnotations()) {
        created.setAnnotations(null);
        return;
      }
      try {
        const client = await core();
        if (!client) return;
        const annotators = await client.request<{ id: string; plugin: string; title: string }[]>("annotations/list", { id });
        const annotator = annotators[0];
        if (!annotator) {
          toast({ title: i18next.t("editor.noAnnotator") });
          return;
        }
        const answer = await client.request<{ plugin: string; lines: AnnotationLine[]; reason: string | null }>("annotations/get", {
          id,
          annotator: annotator.id,
        });
        if (answer.reason) {
          await loadNamespaces(client, [answer.plugin]);
          toast({ title: pluginText(answer.plugin, answer.reason), tone: "warning" });
          return;
        }
        created.setAnnotations(answer.lines);
      } catch (reason) {
        toast({ title: i18next.t("editor.annotationsFailed"), description: errorText(reason), tone: "danger" });
      }
    };
    // Code > Generate: what the file's generator can generate at the cursor, chosen by the
    // user and made in the editor as one change.
    const generate = async () => {
      try {
        const client = await core();
        if (!client) return;
        if ((await settled(created.sync)) === null) return;
        const offset = created.view.state.selection.main.head;
        const found = await client.request<{
          version: number;
          plugin: string | null;
          actions: GenerateAction[];
        }>("generate/actions", { id, offset });
        if (!found.plugin) {
          toast({ title: i18next.t("editor.noGenerator") });
          return;
        }
        if (found.actions.length === 0) {
          toast({ title: i18next.t("editor.generate.nothing") });
          return;
        }
        await loadNamespaces(client, [found.plugin]);
        const choice = await chooseGeneration(found.plugin, found.actions);
        if (!choice) {
          created.view.focus();
          return;
        }
        const answer = await client.request<{
          version: number;
          plugin: string | null;
          edits: TextEdit[];
          cursor: number | null;
          reason: string | null;
        }>("generate/apply", {
          id,
          version: found.version,
          offset,
          action: choice.action.id,
          members: choice.members,
        });
        if (answer.reason && answer.plugin) {
          toast({ title: pluginText(answer.plugin, answer.reason), tone: "warning" });
          created.view.focus();
        } else if (!created.applyEdits(answer.version, answer.edits, answer.cursor)) {
          created.view.focus();
        }
      } catch (reason) {
        toast({ title: errorText(reason), tone: "danger" });
      }
    };
    // Edit > Surround With: a template around the code selected, or the line of the cursor.
    const surroundWith = async () => {
      try {
        const version = await settled(created.sync);
        if (version === null) return;
        const { from, to } = created.view.state.selection.main;
        const found = await askTemplates("templates/surround", version, { from, to });
        if (found.items.length === 0) {
          toast({ title: i18next.t("editor.surround.nothing") });
          return;
        }
        const index = await chooseRow(i18next.t("editor.surround.title"), found.items.map((item) => item.description || item.abbreviation));
        const item = index === null ? undefined : found.items[index];
        if (!item || !created.insertTemplate(version, found.from, found.to, item.snippet)) created.view.focus();
      } catch (reason) {
        toast({ title: errorText(reason), tone: "danger" });
      }
    };
    // Refactor > Rename: the name at the cursor, renamed everywhere by the file's language.
    const rename = async () => {
      try {
        const client = await core();
        if (!client) return;
        const version = await settled(created.sync);
        if (version === null) return;
        const offset = created.view.state.selection.main.head;
        type Problem = { problem: string; plugin: string | null };
        const word = (answer: Problem) => {
          const key = answer.problem;
          return answer.plugin ? pluginText(answer.plugin, key) : i18next.t(key as never);
        };
        const prepared = await client.request<
          ({ start: number; end: number; name: string; textOccurrences: boolean; plugin: string | null } | Problem) | null
        >("language/prepareRename", { id, version, offset });
        if (prepared?.plugin) await loadNamespaces(client, [prepared.plugin]);
        if (!prepared) {
          toast({ title: i18next.t("editor.rename.nothing") });
          return;
        }
        if ("problem" in prepared) {
          toast({ title: word(prepared), tone: "warning" });
          return;
        }
        const at = created.view.coordsAtPos(prepared.start);
        const choice = await askRename({
          name: prepared.name,
          left: at?.left ?? window.innerWidth / 3,
          top: at?.bottom ?? window.innerHeight / 3,
          textOccurrences: prepared.textOccurrences,
        });
        created.view.focus();
        if (!choice || choice.name === prepared.name) return;
        const answer = await client.request<({ changeSet: ChangeSet; plugin: string | null } | Problem) | null>("language/rename", {
          id,
          version,
          offset,
          newName: choice.name,
          textOccurrences: choice.mentions,
        });
        if (!answer) toast({ title: i18next.t("editor.rename.nothing") });
        else if ("problem" in answer) toast({ title: word(answer), tone: "warning" });
        else await refactor(answer.changeSet, answer.plugin, choice.preview);
      } catch (reason) {
        toast({ title: errorText(reason), tone: "danger" });
      }
    };
    // Refactor > Move: the class of the file, or the package at the cursor, to another package.
    const move = async () => {
      try {
        const client = await core();
        if (!client) return;
        const version = await settled(created.sync);
        if (version === null) return;
        const offset = created.view.state.selection.main.head;
        type Problem = { problem: string; plugin: string | null };
        const word = (answer: Problem) =>
          answer.plugin ? pluginText(answer.plugin, answer.problem) : i18next.t(answer.problem as never);
        const subject = await client.request<((MoveSubject & { plugin: string | null }) | Problem) | null>("language/prepareMove", {
          id,
          version,
          offset,
        });
        if (subject?.plugin) await loadNamespaces(client, [subject.plugin]);
        if (!subject) {
          toast({ title: i18next.t("editor.move.nothing") });
          return;
        }
        if ("problem" in subject) {
          toast({ title: word(subject), tone: "warning" });
          return;
        }
        const choice = await askMove(subject);
        created.view.focus();
        if (!choice) return;
        const answer = await client.request<({ changeSet: ChangeSet; plugin: string | null } | Problem) | null>("language/move", {
          id,
          version,
          offset,
          target: choice.target,
        });
        if (!answer) toast({ title: i18next.t("editor.move.nothing") });
        else if ("problem" in answer) toast({ title: word(answer), tone: "warning" });
        else await refactor(answer.changeSet, answer.plugin, choice.preview);
      } catch (reason) {
        toast({ title: errorText(reason), tone: "danger" });
      }
    };
    // The editor's context menu: a right click outside the selection moves the cursor there
    // first, so what the menu does (rename, find usages…) is about what was clicked.
    const onContextMenu = (event: MouseEvent) => {
      event.preventDefault();
      const { view } = created;
      const at = view.posAtCoords({ x: event.clientX, y: event.clientY });
      const selection = view.state.selection.main;
      if (at !== null && (at < selection.from || at > selection.to)) view.dispatch({ selection: { anchor: at } });
      view.focus();
      const { path, readonly } = tab.document;
      const name = path.split(/[\\/]/).pop() ?? "";
      const dot = name.lastIndexOf(".");
      const { head } = view.state.selection.main;
      void openContextMenu(
        "Editor.Popup",
        { x: event.clientX, y: event.clientY },
        {
          context: {
            "editor.path": path,
            "editor.extension": dot > 0 ? name.slice(dot + 1) : "",
            "editor.hasSelection": !view.state.selection.main.empty,
            "editor.readonly": readonly,
          },
          args: { path, offset: head },
        },
        false,
        editorEntries(path, view.state.doc.toString(), view.state.doc.lineAt(head).number - 1),
        undefined,
        ["platform.runFile", "platform.debugFile"],
      );
    };
    created.view.dom.addEventListener("contextmenu", onContextMenu);
    // Refactor > Extract: the selected expression, or one around the cursor, into a variable,
    // a constant, a field or a parameter.
    const extract = async (kind: ExtractKind) => {
      try {
        const client = await core();
        if (!client) return;
        const version = await settled(created.sync);
        if (version === null) return;
        const { from, to } = created.view.state.selection.main;
        type Problem = { problem: string; plugin: string | null };
        type Prepared = ((ExtractTarget | { choices: ExtractChoice[] }) & { plugin: string | null }) | Problem;
        const word = (answer: Problem) =>
          answer.plugin ? pluginText(answer.plugin, answer.problem) : i18next.t(answer.problem as never);
        const prepare = (start: number, end: number) =>
          client.request<Prepared | null>("language/prepareExtract", { id, version, start, end, kind });
        let prepared = await prepare(from, to);
        if (prepared?.plugin) await loadNamespaces(client, [prepared.plugin]);
        if (prepared && "choices" in prepared) {
          const show = (choice: ExtractChoice) =>
            created.view.dispatch({ selection: { anchor: choice.start, head: choice.end }, scrollIntoView: true });
          const chosen = await chooseExpression(kind, prepared.choices, show);
          if (!chosen) {
            created.view.dispatch({ selection: { anchor: from, head: to } });
            created.view.focus();
            return;
          }
          show(chosen);
          prepared = await prepare(chosen.start, chosen.end);
        }
        if (!prepared || "choices" in prepared) {
          toast({ title: i18next.t("editor.extract.nothing") });
          return;
        }
        if ("problem" in prepared) {
          toast({ title: word(prepared), tone: "warning" });
          return;
        }
        const target = prepared;
        created.view.dispatch({ selection: { anchor: target.start, head: target.end } });
        const answer = await askExtract(kind, target);
        created.view.focus();
        if (!answer) return;
        const done = await client.request<({ changeSet: ChangeSet; plugin: string | null } | Problem) | null>("language/extract", {
          id,
          version,
          start: target.start,
          end: target.end,
          kind,
          name: answer.name,
          all: answer.all,
        });
        if (!done) toast({ title: i18next.t("editor.extract.nothing") });
        else if ("problem" in done) toast({ title: word(done), tone: "warning" });
        else await refactor(done.changeSet, done.plugin, answer.preview);
      } catch (reason) {
        toast({ title: errorText(reason), tone: "danger" });
      }
    };
    // Refactor > Inline: what the name at the cursor stands for, written out where it is used.
    const inline = async () => {
      try {
        const client = await core();
        if (!client) return;
        const version = await settled(created.sync);
        if (version === null) return;
        const offset = created.view.state.selection.main.head;
        type Problem = { problem: string; plugin: string | null };
        const word = (answer: Problem) =>
          answer.plugin ? pluginText(answer.plugin, answer.problem) : i18next.t(answer.problem as never);
        const subject = await client.request<((InlineSubject & { plugin: string | null }) | Problem) | null>("language/prepareInline", {
          id,
          version,
          offset,
        });
        if (subject?.plugin) await loadNamespaces(client, [subject.plugin]);
        if (!subject) {
          toast({ title: i18next.t("editor.inline.nothing") });
          return;
        }
        if ("problem" in subject) {
          toast({ title: word(subject), tone: "warning" });
          return;
        }
        const choice = await askInline(subject);
        created.view.focus();
        if (!choice) return;
        const answer = await client.request<({ changeSet: ChangeSet; plugin: string | null } | Problem) | null>("language/inline", {
          id,
          version,
          offset,
          all: choice.all,
        });
        if (!answer) toast({ title: i18next.t("editor.inline.nothing") });
        else if ("problem" in answer) toast({ title: word(answer), tone: "warning" });
        else await refactor(answer.changeSet, answer.plugin, choice.preview);
      } catch (reason) {
        toast({ title: errorText(reason), tone: "danger" });
      }
    };
    // Refactor > Change Signature: the name, return type and parameters of the method at the cursor.
    const changeSignature = async () => {
      try {
        const client = await core();
        if (!client) return;
        const version = await settled(created.sync);
        if (version === null) return;
        const offset = created.view.state.selection.main.head;
        type Problem = { problem: string; plugin: string | null };
        const word = (answer: Problem) =>
          answer.plugin ? pluginText(answer.plugin, answer.problem) : i18next.t(answer.problem as never);
        const signature = await client.request<((MethodSignature & { plugin: string | null }) | Problem) | null>(
          "language/prepareChangeSignature",
          { id, version, offset },
        );
        if (signature?.plugin) await loadNamespaces(client, [signature.plugin]);
        if (!signature) {
          toast({ title: i18next.t("editor.signature.nothing") });
          return;
        }
        if ("problem" in signature) {
          toast({ title: word(signature), tone: "warning" });
          return;
        }
        const choice = await askSignature(signature);
        created.view.focus();
        if (!choice) return;
        const answer = await client.request<({ changeSet: ChangeSet; plugin: string | null } | Problem) | null>("language/changeSignature", {
          id,
          version,
          offset,
          signature: choice.signature,
        });
        if (!answer) toast({ title: i18next.t("editor.signature.nothing") });
        else if ("problem" in answer) toast({ title: word(answer), tone: "warning" });
        else await refactor(answer.changeSet, answer.plugin, choice.preview);
      } catch (reason) {
        toast({ title: errorText(reason), tone: "danger" });
      }
    };
    // Refactor > Safe Delete: the declaration at the cursor, its usages looked over first.
    const safeDelete = async () => {
      try {
        const client = await core();
        if (!client) return;
        const version = await settled(created.sync);
        if (version === null) return;
        const offset = created.view.state.selection.main.head;
        type Problem = { problem: string; plugin: string | null };
        const word = (answer: Problem) =>
          answer.plugin ? pluginText(answer.plugin, answer.problem) : i18next.t(answer.problem as never);
        const subject = await client.request<((DeleteSubject & { plugin: string | null }) | Problem) | null>("language/prepareSafeDelete", {
          id,
          version,
          offset,
        });
        if (subject?.plugin) await loadNamespaces(client, [subject.plugin]);
        if (!subject) {
          toast({ title: i18next.t("editor.safeDelete.nothing") });
          return;
        }
        if ("problem" in subject) {
          toast({ title: word(subject), tone: "warning" });
          return;
        }
        const preview = await askSafeDelete(subject);
        created.view.focus();
        if (preview === null) return;
        const answer = await client.request<({ changeSet: ChangeSet; plugin: string | null } | Problem) | null>("language/safeDelete", {
          id,
          version,
          offset,
        });
        if (!answer) toast({ title: i18next.t("editor.safeDelete.nothing") });
        else if ("problem" in answer) toast({ title: word(answer), tone: "warning" });
        else await refactor(answer.changeSet, answer.plugin, preview);
      } catch (reason) {
        toast({ title: errorText(reason), tone: "danger" });
      }
    };
    // Code > Show Quick Fixes: the fixes for the problems at the cursor, one picked and made.
    // AI edits: the selection, else the cursor's line; the answer is shown as a change set.
    const aiRange = () => {
      const { state } = created.view;
      const range = state.selection.main;
      if (!range.empty) return { from: range.from, to: range.to };
      const line = state.doc.lineAt(range.head);
      return { from: line.from, to: Math.min(line.to + 1, state.doc.length) };
    };
    const aiRun = async (instruction: string, range: { from: number; to: number }) => {
      if ((await settled(created.sync)) === null) return;
      await rewrite(tab.document.path, created.view.state.doc.toString(), range.from, range.to, instruction);
    };
    const aiEdit = async () => {
      const range = aiRange();
      const instruction = await askInstruction();
      created.view.focus();
      if (instruction) await aiRun(instruction, range);
    };
    const aiDocument = async () => {
      await aiRun(i18next.t("ai.edit.documentInstruction"), aiRange());
    };
    const aiFix = async () => {
      const { state } = created.view;
      const [problem] = problemsAt(state, state.selection.main);
      if (!problem) {
        toast({ title: i18next.t("ai.edit.noProblem") });
        return;
      }
      const from = state.doc.lineAt(problem.from).from;
      const end = state.doc.lineAt(problem.to);
      await aiRun(i18next.t("ai.edit.fixInstruction", { problem: problem.message }), {
        from,
        to: Math.min(end.to + 1, state.doc.length),
      });
    };
    const aiTests = async () => {
      const { state } = created.view;
      const main = state.selection.main;
      const lines = main.empty
        ? undefined
        : { first: state.doc.lineAt(main.from).number, last: state.doc.lineAt(main.to).number };
      await generateTests(tab.document.path, lines);
    };
    const aiExplain = async () => {
      if (created.view.state.selection.main.empty) {
        toast({ title: i18next.t("ai.edit.selectFirst") });
        return;
      }
      await explainSelection();
    };
    const quickFixes = async () => {
      try {
        const client = await core();
        if (!client) return;
        const version = await settled(created.sync);
        if (version === null) return;
        const offset = created.view.state.selection.main.head;
        type Problem = { problem: string; plugin: string | null };
        const found = await client.request<{ fixes: QuickFix[]; plugin: string | null } | null>("language/quickFixes", {
          id,
          version,
          offset,
        });
        if (!found?.plugin || found.fixes.length === 0) {
          toast({ title: i18next.t("editor.quickFix.nothing") });
          return;
        }
        await loadNamespaces(client, [found.plugin]);
        const fix = await chooseQuickFix(found.plugin, found.fixes);
        created.view.focus();
        if (!fix) return;
        const answer = await client.request<({ changeSet: ChangeSet; plugin: string | null } | Problem) | null>("language/quickFix", {
          id,
          version,
          offset,
          fix: fix.id,
        });
        if (!answer) toast({ title: i18next.t("editor.quickFix.nothing") });
        else if ("problem" in answer) {
          const title = answer.plugin ? pluginText(answer.plugin, answer.problem) : i18next.t(answer.problem as never);
          toast({ title, tone: "warning" });
        } else await refactor(answer.changeSet, answer.plugin, false);
      } catch (reason) {
        toast({ title: errorText(reason), tone: "danger" });
      }
    };
    // Refactor > Pull Members Up / Push Members Down: members of the class at the cursor.
    const moveMembers = async (up: boolean) => {
      try {
        const client = await core();
        if (!client) return;
        const version = await settled(created.sync);
        if (version === null) return;
        const offset = created.view.state.selection.main.head;
        const direction = up ? "up" : "down";
        type Problem = { problem: string; plugin: string | null };
        const word = (answer: Problem) =>
          answer.plugin ? pluginText(answer.plugin, answer.problem) : i18next.t(answer.problem as never);
        const subject = await client.request<((Omit<MembersSubject, "up"> & { plugin: string | null }) | Problem) | null>(
          "language/prepareMoveMembers",
          { id, version, offset, direction },
        );
        if (subject?.plugin) await loadNamespaces(client, [subject.plugin]);
        if (!subject) {
          toast({ title: i18next.t("editor.members.nothing") });
          return;
        }
        if ("problem" in subject) {
          toast({ title: word(subject), tone: "warning" });
          return;
        }
        const choice = await askMembers({ ...subject, up });
        created.view.focus();
        if (!choice) return;
        const answer = await client.request<({ changeSet: ChangeSet; plugin: string | null } | Problem) | null>("language/moveMembers", {
          id,
          version,
          offset,
          direction,
          members: choice.members,
          target: choice.target,
          abstract: choice.abstract,
        });
        if (!answer) toast({ title: i18next.t("editor.members.nothing") });
        else if ("problem" in answer) toast({ title: word(answer), tone: "warning" });
        else await refactor(answer.changeSet, answer.plugin, choice.preview);
      } catch (reason) {
        toast({ title: errorText(reason), tone: "danger" });
      }
    };
    const extractions: Partial<Record<string, ExtractKind>> = {
      extractVariable: "variable",
      extractConstant: "constant",
      extractField: "field",
      extractParameter: "parameter",
      extractMethod: "method",
    };
    const runCommand = (command: string): boolean => {
      if (previewCommand(command)) return true;
      if (!WITHOUT_TEXT.has(command)) showText();
      if (command === "reformatCode") void reformat();
      else if (command === "annotate") void annotate();
      else if (command === "codePicture") showCodePicture(created.view, tab.document.name);
      else if (command === "generate") void generate();
      else if (command === "surroundWith") void surroundWith();
      else if (command === "rename") void rename();
      else if (command === "move") void move();
      else if (command === "inline") void inline();
      else if (command === "changeSignature") void changeSignature();
      else if (command === "safeDelete") void safeDelete();
      else if (command === "quickFixes") void quickFixes();
      else if (command === "aiEdit") void aiEdit();
      else if (command === "aiDocument") void aiDocument();
      else if (command === "aiFix") void aiFix();
      else if (command === "aiTests") void aiTests();
      else if (command === "aiExplain") void aiExplain();
      else if (command === "pullUp") void moveMembers(true);
      else if (command === "pushDown") void moveMembers(false);
      else if (extractions[command]) void extract(extractions[command]);
      else return created.run(command);
      return true;
    };
    const detachCommands = attachCommands(tab.key, {
      run: runCommand,
      unsent: () => !created.sync.settled,
      settle: () => settled(created.sync, SEND_MS),
      version: () => created.sync.version,
      focus: () => created.view.focus(),
      playMacro: (steps, times, clipboard) => playMacro(created.view, steps, times, clipboard, (command) => void created.run(command)),
      outline: () => created.outline(),
      goTo: (pos) => {
        showText();
        created.goTo(pos);
      },
      place: () => {
        const { state } = created.view;
        return { text: state.doc.toString(), line: state.doc.lineAt(state.selection.main.head).number - 1 };
      },
      selection: () => {
        const { state } = created.view;
        const range = state.selection.main;
        if (range.empty) return null;
        return {
          text: state.sliceDoc(range.from, range.to),
          from: state.doc.lineAt(range.from).number - 1,
          to: state.doc.lineAt(range.to).number - 1,
        };
      },
    });
    // The keys of another editor's, when a plugin brings them and the user wants them.
    const stopKeys = followKeys((keys) =>
      created.setKeys(
        keys && {
          ...keys,
          host: {
            run: runCommand,
            undo: () => history("undo"),
            redo: () => history("redo"),
            save,
            close: () => {
              const { groups } = useEditor.getState().layout;
              const group = Object.keys(groups).find((name) => groups[name]?.tabs.some((open) => open.key === tab.key));
              if (group) void closeTab(group, tab.key);
            },
          },
        },
      ),
    );
    let live = true;
    // The structure (folds, tag pairs, outline, problems) follows the text after a pause; one
    // question at a time, asked again once if the text changed meanwhile.
    let timer: ReturnType<typeof setTimeout> | undefined;
    let asking = false;
    let again = false;
    // The plugins that gave the structure shown, so that their word that it is stale is heard.
    let shownBy: string[] = [];
    // Which question for an outline is the last: earlier ones are not waited for.
    let outlineTurn = 0;
    const fetchOutline = async (turn: number, tried: number) => {
      const current = () => live && turn === outlineTurn;
      try {
        const answer = await call<OutlineAnswer>("language/outline", { version: created.sync.version });
        if (current()) created.applyOutline(answer);
      } catch (reason) {
        // The text went on, which asks anew, or the server is still busy with the project.
        if (tried < OUTLINE_TRIES) setTimeout(() => current() && void fetchOutline(turn, tried + 1), OUTLINE_RETRY_MS);
        else console.warn("language/outline", reason);
      }
    };
    const fetchStructure = async () => {
      asking = true;
      try {
        const client = await core();
        if (!client || !live) return;
        const answer = await client.request<StructureParams>("structure/get", {
          id,
        });
        const plugin = answer.plugin ?? "";
        const speakers = [
          ...new Set(answer.diagnostics.map((d) => d.plugin ?? plugin)),
        ].filter((p) => p !== "");
        if (speakers.length > 0) await loadNamespaces(client, speakers);
        if (!live) return;
        shownBy = [plugin, ...(answer.injected ?? [])].filter((p) => p !== "");
        // A plugin's own outline goes first; else the language servers are asked, and the one
        // shown stays until they answer.
        const ask = info.outline && !answer.outline?.length;
        outlineTurn += 1;
        created.applyStructure(ask ? { ...answer, outline: null } : answer, (d) =>
          pluginText(d.plugin ?? plugin, d.key, d.params),
        );
        if (ask) void fetchOutline(outlineTurn, 0);
      } catch (reason) {
        console.warn("structure/get", reason);
      } finally {
        asking = false;
        if (again && live) {
          again = false;
          askStructure();
        }
      }
    };
    const askStructure = () => {
      clearTimeout(timer);
      timer = setTimeout(() => {
        if (asking) again = true;
        else void fetchStructure();
      }, STRUCTURE_PAUSE_MS);
    };
    // Plugins' line markers follow the text after a longer pause, and the plugins' word that
    // what they know changed.
    let markersTimer: ReturnType<typeof setTimeout> | undefined;
    const markerHandlers: LineMarkerHandlers = {
      tooltip: (marker) => pluginText(marker.plugin, marker.tooltip, marker.params),
      open: (marker) => {
        if (marker.targets.length === 1) showTarget(marker.targets[0]!);
        else choosePlace(marker.targets, "definition", showTarget, pluginText(marker.plugin, marker.tooltip, marker.params));
      },
    };
    // What the lines with a main method or a test run, from the same pause.
    const placeHandlers: RunPlaceHandlers = {
      tooltip: (places, result) =>
        [
          ...places.map((place) => i18next.t("run.here.run", { name: place.name })),
          ...(result ? [i18next.t(result === "passed" ? "run.here.passed" : "run.here.failed")] : []),
        ].join("\n"),
      result: (places) => {
        const test = places.find((place) => place.tests && place.location !== undefined);
        return test ? resultAt(test.location) : null;
      },
      open: (places, line, anchor) => {
        const box = anchor.getBoundingClientRect();
        const start = (place: RunPlace, mode: RunMode) =>
          void runAt({ path: tab.document.path, text: created.view.state.doc.toString(), line, mode, type: place.type });
        openMenu(
          { x: box.right, y: box.bottom },
          places.flatMap((place) => [
            { kind: "item" as const, id: `run:${place.type}`, label: i18next.t("run.here.run", { name: place.name }), onSelect: () => start(place, "run") },
            {
              kind: "item" as const,
              id: `debug:${place.type}`,
              label: i18next.t("run.here.debug", { name: place.name }),
              disabled: !place.debuggable,
              onSelect: () => start(place, "debug"),
            },
            ...(place.coverable
              ? [
                  {
                    kind: "item" as const,
                    id: `coverage:${place.type}`,
                    label: i18next.t("run.here.coverage", { name: place.name }),
                    onSelect: () => start(place, "coverage"),
                  },
                ]
              : []),
          ]),
        );
      },
    };
    const fetchPlaces = async () => {
      try {
        const client = await core();
        if (!client || !live) return;
        const text = created.view.state.doc.toString();
        const places = await client.request<RunPlace[]>("run/places", { path: tab.document.path, text });
        // Typed on meanwhile: asked again after the pause.
        if (live && created.view.state.doc.toString() === text) created.setRunPlaces(places, placeHandlers);
      } catch (reason) {
        console.warn("run/places", reason);
      }
    };
    const askMarkers = () => {
      clearTimeout(markersTimer);
      markersTimer = setTimeout(async () => {
        void fetchPlaces();
        try {
          const client = await core();
          if (!client || !live) return;
          const markers = await client.request<LineMarkerInfo[]>("markers/get", { id });
          const plugins = [...new Set(markers.map((m) => m.plugin))];
          if (plugins.length > 0) await loadNamespaces(client, plugins);
          if (live) created.setLineMarkers(markers, markerHandlers);
        } catch (reason) {
          console.warn("markers/get", reason);
        }
      }, MARKERS_PAUSE_MS);
    };
    const stopMarkers = created.sync.onVersion(askMarkers);
    // Which lines the latest measured run went through, unless the text changed since.
    const askCoverage = async () => {
      try {
        const client = await core();
        if (!client || !live) return;
        const lines = await client.request<CoverageLines | null>("coverage/lines", { path: tab.document.path });
        if (!live) return;
        created.setCoverage(useEditor.getState().dirty[id] ? null : lines, {
          covered: i18next.t("run.coverage.covered"),
          partly: i18next.t("run.coverage.partly"),
          missed: i18next.t("run.coverage.missed"),
        });
      } catch (reason) {
        console.warn("coverage/lines", reason);
      }
    };
    const stopCoverage = onCoverage(() => void askCoverage());
    void askCoverage();
    const stopResults = onResults(() => created.refreshRunResults());
    askMarkers();
    // The file's base (its version in version control, say), marking the lines changed since
    // beside the line numbers. Asked again after a save, when files' version control state
    // changed, and when the window comes back, as any of them may have changed it.
    let baseTimer: ReturnType<typeof setTimeout> | undefined;
    let tracked: { tracker: string; title: string; text: string; staging: boolean } | null = null;
    const changeHandlers: ChangeHandlers = {
      open: (change, anchor) => {
        const base = tracked;
        if (!base) return;
        showChange({
          title: base.title,
          lines: baseLines(base.text, change),
          anchor: anchor.getBoundingClientRect(),
          rollback: () => {
            created.rollbackChange(change);
            created.view.focus();
          },
          stage: base.staging
            ? async () => {
                try {
                  const client = await core();
                  if (!client) return;
                  const text = staged(base.text, created.view.state.doc.toString(), change);
                  await client.request("changes/stage", { id, tracker: base.tracker, text });
                  askBase();
                } catch (reason) {
                  toast({ title: i18next.t("editor.changes.stageFailed"), description: errorText(reason), tone: "danger" });
                }
              }
            : undefined,
        });
      },
    };
    const askBase = () => {
      clearTimeout(baseTimer);
      baseTimer = setTimeout(async () => {
        try {
          const client = await core();
          if (!client || !live) return;
          const answer = await client.request<{ tracker: string; plugin: string; title: string; text: string; staging: boolean } | null>(
            "changes/base",
            { id },
          );
          if (answer) await loadNamespaces(client, [answer.plugin]);
          if (!live) return;
          tracked = answer && { ...answer, title: pluginText(answer.plugin, answer.title) };
          created.setChangeBase(tracked?.text ?? null, changeHandlers);
          created.refreshLineNotes();
        } catch (reason) {
          console.warn("changes/base", reason);
        }
      }, BASE_PAUSE_MS);
    };
    askBase();
    // Who last changed the line the cursor is on, after its text.
    const notes = {
      settled: () => settled(created.sync),
      version: () => created.sync.version,
      ask: async () => {
        const client = await core();
        if (!client) return null;
        const annotators = await client.request<{ id: string; inline: boolean }[]>("annotations/list", { id });
        const annotator = annotators.find((one) => one.inline);
        if (!annotator) return null;
        const answer = await client.request<{ lines: AnnotationLine[] }>("annotations/get", { id, annotator: annotator.id });
        return answer.lines;
      },
    };
    let noted = false;
    const showNotes = (values: Record<string, unknown>) => {
      const wanted = values["editor.inlineNotes"] !== false;
      if (wanted !== noted) created.setLineNotes(wanted ? notes : null);
      noted = wanted;
    };
    showNotes(useSettings.getState().values);
    const stopNotes = useSettings.subscribe((state) => showNotes(state.values));
    const stopAgent = tab.document.readonly
      ? undefined
      : markAgentChanges(created, tab.document.path, () => settled(created.sync));
    // A change shown is out of date once the text changes.
    const stopChangeShown = created.sync.onVersion(closeChange);
    window.addEventListener("focus", askBase);
    const stopStructure = created.sync.onVersion(askStructure);
    let stopStale: (() => void) | undefined;
    let stopBaseSaved: (() => void) | undefined;
    let stopBaseMarks: (() => void) | undefined;
    void core()?.then((client) => {
      if (!live) return;
      stopStale = client.subscribe("structure/stale", (params) => {
        const plugin = (params as { plugin?: unknown } | null)?.plugin;
        if (typeof plugin === "string" && shownBy.includes(plugin)) {
          askStructure();
          // What the plugin learned may change its hints too.
          created.run("refreshInlayHints");
        }
        if (typeof plugin === "string") askMarkers();
      });
      stopBaseSaved = client.subscribe("document/saved", (params) => {
        if ((params as { id?: unknown } | null)?.id === id) askBase();
      });
      stopBaseMarks = client.subscribe("files/decorations", askBase);
    });
    askStructure();
    setShownEditor(created);
    void grammarFor(tab.document.path).then((grammar) => {
      if (live && grammar)
        created.setHighlighting(
          textmateHighlighting(grammar.registry, grammar.scopeName),
        );
    });
    // Moved within the splits: the text it was opened with may be out of date.
    if (shownBefore.has(tab.key)) void created.sync.resync();
    shownBefore.add(tab.key);
    return () => {
      stopDebug();
      stopBookmarks();
      live = false;
      clearTimeout(timer);
      clearTimeout(markersTimer);
      clearTimeout(baseTimer);
      stopMarkers();
      stopResults();
      stopCoverage();
      stopChangeShown();
      stopNotes();
      closeColor();
      stopAgent?.();
      stopBaseSaved?.();
      stopBaseMarks?.();
      window.removeEventListener("focus", askBase);
      stopStructure();
      stopStale?.();
      detachCommands();
      stopKeys();
      stopIndentation();
      created.view.dom.removeEventListener("contextmenu", onContextMenu);
      detach();
      detachRevealer();
      endPeek(tab.document.path);
      templatesWanted = false;
      stopTemplates?.();
      created.destroy();
      editor.current = null;
      setShownEditor(null);
    };
    // One editor per tab: later text arrives through the sync, not through props.
  }, [tab.key]);

  useEffect(() => {
    if (visible && focus && !alone && mayTakeFocus(tab)) editor.current?.view.focus();
  }, [visible, focus, alone, tab.preview]);

  // Shown again: a place it was asked to show while hidden.
  useEffect(() => {
    if (visible) flushReveal(tab.key);
  }, [visible, tab.key]);

  // The user's editor settings apply to open editors at once.
  const values = useSettings((state) => state.values);
  useEffect(() => {
    editor.current?.setOptions(editorOptions(values));
  }, [values]);

  return (
    <div
      className={cn(
        "flex min-h-0 min-w-0 flex-1 flex-col",
        !visible && "hidden",
      )}
    >
      <Views views={tab.document.views} current={tab.document.path} />
      <div className={cn("relative flex min-h-0 min-w-0 flex-1", layout === "below" && "flex-col")}>
        {/* Not taken away while only the preview shows: it keeps its place, which the preview follows. */}
        <div ref={host} className={cn(alone ? "invisible absolute inset-0" : "min-h-0 min-w-0 flex-1", "overflow-hidden")} />
        {layout !== "editor" && shownEditor && (
          <PreviewPanel path={tab.document.path} layout={layout} focus={visible && focus} mayFocus={() => mayTakeFocus(tab)}>
            {kind === "markdown" && <MarkdownPreview path={tab.document.path} editor={shownEditor} />}
            {kind === "table" && <TablePreview editor={shownEditor} />}
            {kind === "block" && <BlockPreview path={tab.document.path} name={tab.document.name} editor={shownEditor} />}
            {kind === "drawing" && <DrawingPreview name={tab.document.name} editor={shownEditor} />}
          </PreviewPanel>
        )}
      </div>
      {path && !alone && (
        <Breadcrumbs
          path={path}
          onGo={(node) => editor.current?.goTo(placeOf(node))}
        />
      )}
    </div>
  );
}
