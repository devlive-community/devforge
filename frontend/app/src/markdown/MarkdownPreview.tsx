import { HEADING_PREFIX, documentMarkdownHtml, type Editor } from "@devforge/editor";
import type { Drawing } from "@devforge/plugin-ui";
import { useEffect, useLayoutEffect, useRef, type MouseEvent } from "react";
import { useTranslation } from "react-i18next";

import { boot } from "../boot.ts";
import { core } from "../dfp.ts";
import { openFile } from "../editor/store.ts";
import { PreviewPanel } from "../preview/PreviewPanel.tsx";
import { drawBlocks } from "./blocks.ts";
import { pathFrom } from "./paths.ts";

/** How long typing must pause before the preview follows it. */
const PAUSE_MS = 120;

const project = () => {
  const { view } = boot();
  return view.kind === "project" ? view.project.path : "";
};

/** Puts the part of `shown` that the editor's first line gives at the top. */
function follow(editor: Editor, shown: HTMLElement): void {
  const { view } = editor;
  const { scrollTop, scrollHeight, clientHeight } = view.scrollDOM;
  if (scrollTop <= 0) shown.scrollTop = 0;
  else if (scrollTop + clientHeight >= scrollHeight - 1) shown.scrollTop = shown.scrollHeight;
  else {
    const block = view.lineBlockAtHeight(scrollTop);
    const line = view.state.doc.lineAt(block.from).number - 1 + (block.height > 0 ? (scrollTop - block.top) / block.height : 0);
    const top = shown.getBoundingClientRect().top - shown.scrollTop;
    let [before, after] = [{ line: 0, at: 0 }, { line: view.state.doc.lines, at: shown.scrollHeight }];
    for (const element of shown.querySelectorAll<HTMLElement>("[data-line]")) {
      const place = { line: Number(element.dataset.line), at: element.getBoundingClientRect().top - top };
      if (place.line <= line) before = place;
      else {
        after = place;
        break;
      }
    }
    const part = after.line > before.line ? (line - before.line) / (after.line - before.line) : 0;
    shown.scrollTop = before.at + part * (after.at - before.at);
  }
}

/** The Markdown document at `path` as it reads, beside its `editor`, following what is typed. */
export function MarkdownPreview({ path, editor }: { path: string; editor: Editor }) {
  const { t } = useTranslation();
  const shown = useRef<HTMLDivElement>(null);

  useLayoutEffect(() => {
    let live = true;
    // Pictures stay while the text changes around them.
    const pictures = new Map<string, Promise<string | null>>();
    const known = new Map<string, string>();
    // Drawings too, until what is typed gives new ones.
    const last = new Map<number, Drawing>();
    let stopDrawing = () => {};
    const picture = (file: string) => {
      let asked = pictures.get(file);
      if (!asked) {
        asked = (async () => {
          const client = await core();
          const found = await client?.request<{ type: string; data: string }>("files/image", { path: file });
          if (!found) return null;
          const url = `data:${found.type};base64,${found.data}`;
          known.set(file, url);
          return url;
        })().catch(() => null);
        pictures.set(file, asked);
      }
      return asked;
    };
    const render = () => {
      const root = shown.current;
      if (!root) return;
      stopDrawing();
      root.innerHTML = documentMarkdownHtml(editor.view.state.doc.toString());
      for (const image of root.querySelectorAll("img")) {
        const address = image.dataset.src ?? "";
        if (!image.alt) image.alt = address;
        const file = pathFrom(path, project(), address);
        const url = file && known.get(file);
        if (url) image.src = url;
        else if (file) void picture(file).then((found) => live && found && (image.src = found));
      }
      stopDrawing = drawBlocks(root, { last, label: t("editor.preview.drawing") });
      follow(editor, root);
    };
    render();
    let timer: ReturnType<typeof setTimeout> | undefined;
    const stop = editor.sync.onVersion(() => {
      clearTimeout(timer);
      timer = setTimeout(render, PAUSE_MS);
    });
    return () => {
      live = false;
      clearTimeout(timer);
      stop();
      stopDrawing();
    };
  }, [editor, path, t]);

  useEffect(() => {
    const { scrollDOM } = editor.view;
    const scrolled = () => shown.current && follow(editor, shown.current);
    scrollDOM.addEventListener("scroll", scrolled, { passive: true });
    return () => scrollDOM.removeEventListener("scroll", scrolled);
  }, [editor]);

  const click = (event: MouseEvent<HTMLDivElement>) => {
    const link = (event.target as HTMLElement).closest("a");
    if (!link) return;
    event.preventDefault();
    const address = link.getAttribute("href") ?? "";
    if (/^https?:\/\//i.test(address)) {
      void core()
        ?.then((client) => client.request("shell/openUrl", { url: address }))
        .catch(() => undefined);
    } else if (address.startsWith("#")) {
      let name = address.slice(1);
      try {
        name = decodeURIComponent(name);
      } catch {
        // As it is written.
      }
      shown.current?.querySelector(`[id="${CSS.escape(HEADING_PREFIX + name)}"], [name="${CSS.escape(HEADING_PREFIX + name)}"]`)?.scrollIntoView({ block: "start" });
    } else {
      const file = pathFrom(path, project(), address);
      if (file) void openFile(file);
    }
  };

  return (
    <PreviewPanel>
        <div
          ref={shown}
          role="document"
          tabIndex={0}
          aria-label={t("editor.preview.title")}
          onClick={click}
          className="df-markdown min-h-0 flex-1 overflow-auto px-6 py-4 pr-12 text-[13px] leading-relaxed break-words text-fg outline-none"
        />
    </PreviewPanel>
  );
}
