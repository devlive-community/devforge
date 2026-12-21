// A model's answer shown as Markdown: headings, lists, emphasis, code, tables, quotes and links.
// HTML the model writes is shown as text; a link opens in the system's browser, as the IDE's
// own page never navigates.

import { modelMarkdownHtml } from "@devforge/editor";
import { type MouseEvent, useMemo } from "react";

import { core } from "../dfp.ts";

/** A click on a link of the answer: the web opens in the browser, nothing else does. */
function follow(event: MouseEvent<HTMLDivElement>) {
  const link = (event.target as HTMLElement).closest("a");
  if (!link) return;
  event.preventDefault();
  const href = link.getAttribute("href") ?? "";
  if (/^https?:\/\//i.test(href)) {
    void core()
      ?.then((client) => client.request("shell/openUrl", { url: href }))
      .catch(() => undefined);
  }
}

export function Markdown({ text }: { text: string }) {
  const html = useMemo(() => modelMarkdownHtml(text), [text]);
  return (
    <div
      className="df-markdown min-w-0 break-words leading-relaxed"
      onClick={follow}
      // Sanitized by `modelMarkdownHtml`; the model's HTML was never read as HTML.
      dangerouslySetInnerHTML={{ __html: html }}
    />
  );
}
