import { createEditor, textmateHighlighting, type DocumentInfo } from "@devforge/editor";
import { cn, toast } from "@devforge/ui";
import { useEffect, useRef } from "react";

import { core } from "../dfp.ts";
import { errorText } from "../errors.ts";
import { grammarFor } from "./grammars.ts";
import type { Tab } from "./layout.ts";
import { editorOptions, useSettings } from "../settings/store.ts";
import { attachEditor, attachRevealer, documentCall, editorSource, loadDecorations } from "./store.ts";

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
    });
    editor.current = created;
    const detach = attachEditor(id, { sync: created.sync, layers: created.layers });
    const detachRevealer = attachRevealer(tab.key, ({ line, from, to }) => created.reveal(line, from, to));
    void loadDecorations(id, created.layers);
    let live = true;
    void grammarFor(tab.document.path).then((grammar) => {
      if (live && grammar) created.setHighlighting(textmateHighlighting(grammar.registry, grammar.scopeName));
    });
    // Moved within the splits: the text it was opened with may be out of date.
    if (shownBefore.has(tab.key)) void created.sync.resync();
    shownBefore.add(tab.key);
    return () => {
      live = false;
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
