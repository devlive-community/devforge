// A model's answer shown as Markdown: headings, lists, emphasis, code, tables, quotes and links.
// HTML the model writes is shown as text; a link opens in the system's browser, as the IDE's
// own page never navigates. Files of the project it names open in the editor.

import { modelMarkdownHtml } from "@devforge/editor";
import { type KeyboardEvent, type MouseEvent, useLayoutEffect, useMemo, useRef } from "react";

import { core } from "../dfp.ts";
import i18n from "../i18n.ts";
import { drawBlocks } from "../markdown/blocks.ts";
import { partsOf, placeIn, type Place } from "./fileNames.ts";
import { lookUp, openPlace, pathOf } from "./files.ts";

/** How long an answer being written rests before the files it names are looked up. */
const REST_MS = 200;

const COPY = '<svg viewBox="0 0 24 24" aria-hidden="true"><rect width="14" height="14" x="8" y="8" rx="2"/><path d="M4 16c-1.1 0-2-.9-2-2V4c0-1.1.9-2 2-2h10c1.1 0 2 .9 2 2"/></svg>';
const DONE = '<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M20 6 9 17l-5-5"/></svg>';

/** Gives each block of code under `root` a button that copies it. */
function copyButtons(root: HTMLElement) {
  for (const pre of root.querySelectorAll("pre")) {
    const box = document.createElement("div");
    box.className = "df-code";
    pre.replaceWith(box);
    const button = document.createElement("button");
    button.type = "button";
    const show = (done: boolean) => {
      button.innerHTML = done ? DONE : COPY;
      button.setAttribute("aria-label", i18n.t(done ? "ai.agent.copied" : "ai.agent.copyCode"));
      button.title = button.getAttribute("aria-label") ?? "";
    };
    show(false);
    button.addEventListener("click", (event) => {
      event.stopPropagation();
      void navigator.clipboard.writeText((pre.textContent ?? "").replace(/\n$/, "")).then(() => {
        show(true);
        setTimeout(() => show(false), 1500);
      });
    });
    box.append(pre, button);
  }
}

/** Follows what was clicked: the web opens in the browser, a file in the editor. */
function follow(event: MouseEvent<HTMLElement> | KeyboardEvent<HTMLElement>) {
  const target = event.target as HTMLElement;
  const file = target.closest<HTMLElement>("[data-file]");
  if (file?.dataset.file) {
    event.preventDefault();
    const line = Number(file.dataset.line);
    void openPlace({ name: file.dataset.file, ...(line ? { line } : {}) });
    return;
  }
  const link = target.closest("a");
  if (!link) return;
  event.preventDefault();
  const href = link.getAttribute("href") ?? "";
  if (/^https?:\/\//i.test(href)) {
    void core()
      ?.then((client) => client.request("shell/openUrl", { url: href }))
      .catch(() => undefined);
    return;
  }
  const place = placeIn(decoded(href));
  if (place) void openPlace(place);
}

function decoded(href: string): string {
  try {
    return decodeURIComponent(href);
  } catch {
    return href;
  }
}

function mark(element: HTMLElement, place: Place) {
  element.dataset.file = place.name;
  if (place.line) element.dataset.line = String(place.line);
  element.setAttribute("role", "link");
  element.tabIndex = 0;
}

/** Makes links of the known files `root` names; returns the names not known. */
function linkFiles(root: HTMLElement): string[] {
  const unknown: string[] = [];
  const texts = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
  const found: Text[] = [];
  while (texts.nextNode()) found.push(texts.currentNode as Text);
  for (const node of found) {
    const parent = node.parentElement;
    if (!parent || parent.closest("a, pre, [data-file]")) continue;
    if (parent.tagName === "CODE") {
      const place = placeIn(node.data);
      if (!place || parent.childNodes.length > 1) continue;
      if (pathOf(place.name)) mark(parent, place);
      else unknown.push(place.name);
      continue;
    }
    const parts = partsOf(node.data);
    if (!parts.some((part) => part.place)) continue;
    let linked = false;
    const pieces = parts.map((part) => {
      if (!part.place) return document.createTextNode(part.text);
      if (!pathOf(part.place.name)) {
        unknown.push(part.place.name);
        return document.createTextNode(part.text);
      }
      const link = document.createElement("span");
      link.textContent = part.text;
      mark(link, part.place);
      linked = true;
      return link;
    });
    if (linked) node.replaceWith(...pieces);
  }
  return unknown;
}

export function Markdown({ text }: { text: string }) {
  const shown = useRef<HTMLDivElement>(null);
  const html = useMemo(() => ({ __html: modelMarkdownHtml(text) }), [text]);
  useLayoutEffect(() => {
    const root = shown.current;
    if (!root) return;
    copyButtons(root);
    const unknown = linkFiles(root);
    if (!unknown.length) return;
    let live = true;
    const timer = setTimeout(() => void lookUp(unknown).then((some) => some && live && linkFiles(root)), REST_MS);
    return () => {
      live = false;
      clearTimeout(timer);
    };
  }, [html]);
  useLayoutEffect(() => {
    if (!shown.current) return;
    return drawBlocks(shown.current, { rest: REST_MS, quiet: true, label: i18n.t("editor.preview.drawing") });
  }, [html]);
  return (
    <div
      ref={shown}
      className="df-markdown min-w-0 break-words leading-relaxed"
      onClick={follow}
      onKeyDown={(event) => event.key === "Enter" && follow(event)}
      // Sanitized by `modelMarkdownHtml`; the model's HTML was never read as HTML.
      dangerouslySetInnerHTML={html}
    />
  );
}
