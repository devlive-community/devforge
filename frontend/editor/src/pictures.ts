// Pictures pasted into the text: the page keeps the picture, and what stands for it is put in.

import type { Extension } from "@codemirror/state";
import { EditorView } from "@codemirror/view";

type Keep = (picture: File, selected: string) => Promise<{ text: string; cursor: number } | null>;

/** Hands a pasted picture to `keep`. Text that comes with one (a table's, a document's) goes first. */
export function pastedPictures(keep: Keep, onError: (reason: unknown) => void): Extension {
  return EditorView.domEventHandlers({
    paste(event, view) {
      const clip = event.clipboardData;
      const picture = [...(clip?.files ?? [])].find((file) => file.type.startsWith("image/"));
      if (!picture || clip?.getData("text/plain")) return false;
      event.preventDefault();
      const { from, to } = view.state.selection.main;
      void keep(picture, view.state.sliceDoc(from, to)).then((made) => {
        if (!made) return;
        // Where the cursor is by now.
        const at = view.state.selection.main;
        view.dispatch({
          changes: { from: at.from, to: at.to, insert: view.state.toText(made.text) },
          selection: { anchor: at.from + made.cursor },
          scrollIntoView: true,
          userEvent: "input.paste",
        });
      }, onError);
      return true;
    },
  });
}
