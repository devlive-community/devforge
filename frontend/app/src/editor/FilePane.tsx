// The tab of a file a plugin's own editor shows (`fileEditor`). The text stays the core's
// document, kept in step as a text editor's is: the module reads and changes it.

import { PlainText, type DocumentInfo, type DocumentSync } from "@devforge/editor";
import type { FileEditorFile } from "@devforge/plugin-ui";
import { cn, toast } from "@devforge/ui";
import { useEffect, useMemo, useRef, useState, type KeyboardEvent } from "react";

import { core } from "../dfp.ts";
import { errorText } from "../errors.ts";
import { PluginModule } from "../workbench/PluginModule.tsx";
import type { FileEditorInfo } from "./fileEditorFor.ts";
import { FILE_COMMAND, OWN_UNDO } from "./filePanes.ts";
import { mayTakeFocus } from "./focus.ts";
import { allTabs, type Tab } from "./layout.ts";
import { whileSaving } from "./saving.ts";
import { attachCommands, attachEditor, documentCall, editorSource, useEditor } from "./store.ts";

/** How long what was changed may take to reach the core. */
const SEND_MS = 10_000;

function settled(sync: DocumentSync): Promise<void> {
  const until = Date.now() + SEND_MS;
  return new Promise((resolve) => {
    const look = () => (sync.settled || Date.now() > until ? resolve() : void setTimeout(look, 15));
    look();
  });
}

/** The document of `tab` for a module, in step with the core from `start` until its return is called. */
function connect(tab: Tab) {
  const { id, path, name, readonly } = tab.document;
  const source = editorSource(tab);
  const listeners = new Set<() => void>();
  const handlers = new Set<(command: string) => boolean>();
  const told = () => {
    for (const listener of listeners) listener();
  };
  const call = async <T,>(method: string, params: object): Promise<T> => {
    const client = await core();
    if (!client) throw new Error("no core");
    return client.request<T>(method, { id, ...params });
  };
  const make = (text: string) =>
    new PlainText({
      me: source,
      version: tab.document.version,
      text,
      channel: {
        edit: (version, changes, group) => call("document/edit", { version, changes, group, source }),
        get: () => call<DocumentInfo>("document/get", {}),
      },
      onChange: told,
      onError: (reason) => toast({ title: errorText(reason), tone: "danger" }),
    });
  let plain = make(tab.document.text);

  let runner: (command: string) => boolean = () => false;
  const file: FileEditorFile = {
    path,
    name,
    readonly,
    text: () => plain.text,
    setText(text, group) {
      if (!readonly) plain.set(text, group ?? null);
    },
    onText(listener) {
      listeners.add(listener);
      return () => void listeners.delete(listener);
    },
    onClosed(listener) {
      const stop = useEditor.subscribe(({ layout }) => {
        if (allTabs(layout).some((open) => open.document.path === path)) return;
        stop();
        listener();
      });
      return stop;
    },
    onCommand(handler) {
      handlers.add(handler);
      return () => void handlers.delete(handler);
    },
  };

  const start = (box: () => HTMLElement | null) => {
    plain = make(plain.text);
    const { sync } = plain;
    const stop = attachEditor(id, { sync, layers: { apply: () => {} } as never });
    // The tab may have shown the text, or been elsewhere, since the document was opened.
    void sync.resync();
    const run = (command: string): boolean => {
      if (command === "undo" || command === "redo") {
        void settled(sync).then(() => documentCall(`document/${command}`, id));
        return true;
      }
      if (command === "save") {
        void whileSaving(settled(sync).then(() => documentCall("document/save", id)));
        return true;
      }
      return [...handlers].some((handler) => handler(command));
    };
    runner = run;
    const stopCommands = attachCommands(tab.key, {
      run,
      unsent: () => !sync.settled,
      settle: () => settled(sync),
      version: () => sync.version,
      focus: () => box()?.focus(),
      playMacro: () => false,
      outline: () => [],
      goTo: () => {},
      place: () => ({ text: plain.text, line: 0 }),
      selection: () => null,
    });
    return () => {
      stopCommands();
      stop();
      // What was typed last still goes to the core.
      void settled(sync).then(() => sync.dispose());
    };
  };
  return { file, start, run: (command: string) => runner(command) };
}

export function FilePane({ tab, editor, visible, focus }: { tab: Tab; editor: FileEditorInfo; visible: boolean; focus: boolean }) {
  const box = useRef<HTMLDivElement>(null);
  const [connected, setConnected] = useState(false);
  const { id, path } = tab.document;
  // One for each document and place, not for each change of the tab.
  const { file, start, run } = useMemo(() => connect(tab), [tab.key, id, path]);
  useEffect(() => {
    const stop = start(() => box.current);
    setConnected(true);
    return () => {
      setConnected(false);
      stop();
    };
  }, [start]);
  useEffect(() => {
    if (visible && focus && mayTakeFocus(tab) && !box.current?.contains(document.activeElement)) box.current?.focus();
  }, [visible, focus, tab.preview]);
  useEffect(() => {
    const at = box.current;
    if (!at) return undefined;
    const told = (event: Event) => {
      if (run((event as CustomEvent<string>).detail)) event.preventDefault();
    };
    at.addEventListener(FILE_COMMAND, told);
    return () => at.removeEventListener(FILE_COMMAND, told);
  }, [run]);
  /** Where no text field undoes for itself. */
  const keyDown = (event: KeyboardEvent<HTMLElement>) => {
    if (event.defaultPrevented || !(event.metaKey || event.ctrlKey) || event.altKey) return;
    if ((event.target as HTMLElement).matches(OWN_UNDO)) return;
    const key = event.key.toLowerCase();
    if (key !== "z" && !(key === "y" && !event.shiftKey)) return;
    event.preventDefault();
    run(key === "y" || event.shiftKey ? "redo" : "undo");
  };
  const given = useMemo(() => ({ file }), [file]);
  return (
    <div ref={box} data-file-pane="" tabIndex={-1} onKeyDown={keyDown} className={cn("flex min-h-0 min-w-0 flex-1 flex-col outline-none", !visible && "hidden")}>
      {connected && <PluginModule plugin={editor.plugin} module={editor.module} version={editor.version} given={given} />}
    </div>
  );
}
