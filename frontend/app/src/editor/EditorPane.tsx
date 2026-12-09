import {
  NO_LANGUAGE,
  createEditor,
  textmateHighlighting,
  type Completions,
  type DocumentInfo,
  type HoverAnswer,
  type LanguageInfo,
  type StructureParams,
  type Target,
} from "@devforge/editor";
import { cn, toast } from "@devforge/ui";
import { useEffect, useRef } from "react";

import { core } from "../dfp.ts";
import { errorText } from "../errors.ts";
import { loadNamespaces, pluginText } from "../i18n.ts";
import { grammarFor } from "./grammars.ts";
import type { Tab } from "./layout.ts";
import { editorOptions, useSettings } from "../settings/store.ts";
import { attachCommands, attachEditor, attachRevealer, documentCall, editorSource, loadDecorations, openFile } from "./store.ts";

/** How long the text rests before its structure is asked for again. */
const STRUCTURE_PAUSE_MS = 300;

/** Tabs whose editor was created before: if one is created again, its text may be stale. */
const shownBefore = new Set<string>();

/** A CodeMirror editor for one tab, kept in step with the core. Hidden tabs stay mounted. */
export function EditorPane({ tab, visible, focus }: { tab: Tab; visible: boolean; focus: boolean }) {
  const host = useRef<HTMLDivElement>(null);
  const editor = useRef<ReturnType<typeof createEditor> | null>(null);

  useEffect(() => {
    const parent = host.current;
    if (!parent) return;
    const { id } = tab.document;
    const source = editorSource(tab);
    const call = async <T,>(method: string, params: Record<string, unknown>) => {
      const client = await core();
      if (!client) throw new Error("no core");
      return client.request<T>(method, { id, ...params });
    };
    // What the document's language servers can do, asked again when the core says it changed.
    let info: LanguageInfo = NO_LANGUAGE;
    const loadInfo = () =>
      void call<LanguageInfo>("language/info", {}).then(
        (answer) => {
          info = answer;
        },
        (reason: unknown) => console.warn("language/info", reason),
      );
    const created = createEditor(parent, {
      me: source,
      options: editorOptions(useSettings.getState().values),
      text: tab.document.text,
      version: tab.document.version,
      channel: {
        edit: (version, changes, group) => call<{ version: number }>("document/edit", { version, changes, group, source }),
        get: () => call<DocumentInfo>("document/get", {}),
      },
      undo: () => void documentCall("document/undo", id),
      redo: () => void documentCall("document/redo", id),
      save: () => void documentCall("document/save", id),
      onError: (reason) => toast({ title: errorText(reason), tone: "danger" }),
      language: {
        info: () => info,
        completion: (version, offset, trigger) => call<Completions>("language/completion", { version, offset, trigger }),
        hover: (version, offset) => call<HoverAnswer | null>("language/hover", { version, offset }),
        definition: (version, offset) => call<Target[]>("language/definition", { version, offset }),
        open: (target: Target) => {
          const { start, end } = target.range;
          const to = end.line === start.line ? end.character : start.character;
          void openFile(target.path, { reveal: { line: start.line, from: start.character, to } });
        },
      },
    });
    editor.current = created;
    const detach = attachEditor(id, { sync: created.sync, layers: created.layers, languageChanged: loadInfo });
    loadInfo();
    const detachRevealer = attachRevealer(tab.key, ({ line, from, to }) => created.reveal(line, from, to));
    void loadDecorations(id, created.layers);
    const detachCommands = attachCommands(tab.key, {
      run: (command) => created.run(command),
      outline: () => created.outline(),
      goTo: (pos) => created.goTo(pos),
    });
    let live = true;
    // The structure (folds, tag pairs, outline, problems) follows the text after a pause; one
    // question at a time, asked again once if the text changed meanwhile.
    let timer: ReturnType<typeof setTimeout> | undefined;
    let asking = false;
    let again = false;
    const fetchStructure = async () => {
      asking = true;
      try {
        const client = await core();
        if (!client || !live) return;
        const answer = await client.request<StructureParams>("structure/get", { id });
        if (answer.plugin && answer.diagnostics.length > 0) await loadNamespaces(client, [answer.plugin]);
        if (!live) return;
        const plugin = answer.plugin ?? "";
        created.applyStructure(answer, (d) => pluginText(plugin, d.key, d.params));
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
    const stopStructure = created.sync.onVersion(askStructure);
    askStructure();
    void grammarFor(tab.document.path).then((grammar) => {
      if (live && grammar) created.setHighlighting(textmateHighlighting(grammar.registry, grammar.scopeName));
    });
    // Moved within the splits: the text it was opened with may be out of date.
    if (shownBefore.has(tab.key)) void created.sync.resync();
    shownBefore.add(tab.key);
    return () => {
      live = false;
      clearTimeout(timer);
      stopStructure();
      detachCommands();
      detach();
      detachRevealer();
      created.destroy();
      editor.current = null;
    };
    // One editor per tab: later text arrives through the sync, not through props.
  }, [tab.key]);

  useEffect(() => {
    if (visible && focus) editor.current?.view.focus();
  }, [visible, focus]);

  // The user's editor settings apply to open editors at once.
  const values = useSettings((state) => state.values);
  useEffect(() => {
    editor.current?.setOptions(editorOptions(values));
  }, [values]);

  return <div ref={host} className={cn("min-h-0 min-w-0 flex-1 overflow-hidden", !visible && "hidden")} />;
}
