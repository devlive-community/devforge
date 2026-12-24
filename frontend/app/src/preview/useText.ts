import type { Editor } from "@devforge/editor";
import { useEffect, useState } from "react";

/** How long typing must pause before a preview follows it. */
const PAUSE_MS = 200;

/** The text of `editor`, a moment after it was typed. */
export function useText(editor: Editor): string {
  const [text, setText] = useState(() => editor.view.state.doc.toString());
  useEffect(() => {
    setText(editor.view.state.doc.toString());
    let timer: ReturnType<typeof setTimeout> | undefined;
    const stop = editor.sync.onVersion(() => {
      clearTimeout(timer);
      timer = setTimeout(() => setText(editor.view.state.doc.toString()), PAUSE_MS);
    });
    return () => {
      clearTimeout(timer);
      stop();
    };
  }, [editor]);
  return text;
}
