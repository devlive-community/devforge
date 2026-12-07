import { createEditor, type DocumentInfo } from "@devforge/editor";
import { toast } from "@devforge/ui";
import { useEffect, useRef } from "react";

import { core } from "../dfp.ts";
import { errorText } from "../errors.ts";
import { attachSync, documentCall, windowLabel } from "./store.ts";

/** A CodeMirror editor over `document`, kept in step with the core. */
export function EditorPane({ document }: { document: DocumentInfo }) {
  const host = useRef<HTMLDivElement>(null);

  useEffect(() => {
    const parent = host.current;
    if (!parent) return;
    const id = document.id;
    const editor = createEditor(parent, {
      me: windowLabel(),
      text: document.text,
      version: document.version,
      channel: {
        async edit(version, changes, group) {
          const client = await core();
          if (!client) throw new Error("no core");
          return client.request<{ version: number }>("document/edit", { id, version, changes, group });
        },
        async get() {
          const client = await core();
          if (!client) throw new Error("no core");
          return client.request<DocumentInfo>("document/get", { id });
        },
      },
      undo: () => void documentCall("document/undo"),
      redo: () => void documentCall("document/redo"),
      save: () => void documentCall("document/save"),
      onError: (reason) => toast({ title: errorText(reason), tone: "danger" }),
    });
    const detach = attachSync(id, editor.sync);
    editor.view.focus();
    return () => {
      detach();
      editor.destroy();
    };
    // One editor per document: later text arrives through the sync, not through props.
  }, [document.id]);

  return <div ref={host} className="h-full min-h-0 min-w-0 flex-1 overflow-hidden" />;
}
