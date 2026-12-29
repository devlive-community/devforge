import { HEADING_PREFIX, documentMarkdownHtml, type Editor } from "@devforge/editor";
import type { Drawing } from "@devforge/plugin-ui";
import { useEffect, useLayoutEffect, useRef, type MouseEvent } from "react";
import { useTranslation } from "react-i18next";

import { boot } from "../boot.ts";
import { core } from "../dfp.ts";
import { openFile } from "../editor/store.ts";
import { drawBlocks } from "./blocks.ts";
import { pathFrom } from "./paths.ts";

/** How long typing must pause before the preview follows it. */
const PAUSE_MS = 120;

const project = () => {
  const { view } = boot();
  return view.kind === "project" ? view.project.path : "";
};

/** How long the editor only settles after it was scrolled to follow: it measures lines as they come into sight. */
const QUIET_MS = 120;

interface Place {
  line: number;
  at: number;
}

/** The places of `shown` whose line is known, around the first that is `past`. */
function around(editor: Editor, shown: HTMLElement, past: (place: Place) => boolean): [Place, Place] {
  const top = shown.getBoundingClientRect().top - shown.scrollTop;
  let before: Place = { line: 0, at: 0 };
  for (const element of shown.querySelectorAll<HTMLElement>("[data-line]")) {
    const place = { line: Number(element.dataset.line), at: element.getBoundingClientRect().top - top };
    if (past(place)) return [before, place];
    before = place;
  }
  return [before, { line: editor.view.state.doc.lines, at: shown.scrollHeight }];
}

const part = (value: number, from: number, to: number) => (to > from ? (value - from) / (to - from) : 0);

/** Puts the part of `shown` that the editor's first line gives at the top. */
function follow(editor: Editor, shown: HTMLElement): void {
  const { view } = editor;
  const { scrollTop, scrollHeight, clientHeight } = view.scrollDOM;
  if (scrollTop <= 0) shown.scrollTop = 0;
  else if (scrollTop + clientHeight >= scrollHeight - 1) shown.scrollTop = shown.scrollHeight;
  else {
    const block = view.lineBlockAtHeight(scrollTop);
    const line = view.state.doc.lineAt(block.from).number - 1 + part(scrollTop, block.top, block.bottom);
    const [before, after] = around(editor, shown, (place) => place.line > line);
    shown.scrollTop = before.at + part(line, before.line, after.line) * (after.at - before.at);
  }
}

/** Puts the line that gives what is at the top of `shown` at the top of the editor. */
function lead(editor: Editor, shown: HTMLElement): void {
  const { view } = editor;
  const { scrollTop, scrollHeight, clientHeight } = shown;
  if (scrollTop <= 0) view.scrollDOM.scrollTop = 0;
  else if (scrollTop + clientHeight >= scrollHeight - 1) view.scrollDOM.scrollTop = view.scrollDOM.scrollHeight;
  else {
    const [before, after] = around(editor, shown, (place) => place.at > scrollTop);
    const line = before.line + part(scrollTop, before.at, after.at) * (after.line - before.line);
    const { doc } = view.state;
    const block = view.lineBlockAt(doc.line(Math.min(doc.lines, Math.floor(line) + 1)).from);
    view.scrollDOM.scrollTop = block.top + (line % 1) * block.height;
  }
}

/** The Markdown document at `path` as it reads, following what is typed in its `editor`; each scrolls with the other. */
export function MarkdownPreview({ path, editor }: { path: string; editor: Editor }) {
  const { t } = useTranslation();
  const shown = useRef<HTMLDivElement>(null);
  // Where the preview was put to follow the editor: a scroll to there is not the user's.
  const put = useRef(0);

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
      put.current = root.scrollTop;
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
    const root = shown.current;
    if (!root) return;
    let quiet = 0;
    const editorScrolled = () => {
      if (performance.now() < quiet) return;
      follow(editor, root);
      put.current = root.scrollTop;
    };
    const shownScrolled = () => {
      if (Math.abs(root.scrollTop - put.current) < 1) return;
      put.current = -1;
      quiet = performance.now() + QUIET_MS;
      lead(editor, root);
    };
    scrollDOM.addEventListener("scroll", editorScrolled, { passive: true });
    root.addEventListener("scroll", shownScrolled, { passive: true });
    return () => {
      scrollDOM.removeEventListener("scroll", editorScrolled);
      root.removeEventListener("scroll", shownScrolled);
    };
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
    <div
      ref={shown}
      role="document"
      tabIndex={0}
      aria-label={t("editor.preview.title")}
      onClick={click}
      className="df-markdown [overflow-anchor:none] min-h-0 flex-1 overflow-auto px-6 py-4 text-[13px] leading-relaxed break-words text-fg outline-none"
    />
  );
}
