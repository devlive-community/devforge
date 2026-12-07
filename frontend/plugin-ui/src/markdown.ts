// A small Markdown subset for plugin texts: headings, paragraphs, bullet and numbered lists,
// fenced code, inline code, strong, emphasis and links. It produces a tree, never HTML, so
// plugin text cannot inject markup.

export type Inline =
  | { kind: "text"; text: string }
  | { kind: "code"; text: string }
  | { kind: "strong"; children: Inline[] }
  | { kind: "emphasis"; children: Inline[] }
  | { kind: "link"; href: string; children: Inline[] };

export type Block =
  | { kind: "heading"; level: 1 | 2 | 3; children: Inline[] }
  | { kind: "paragraph"; children: Inline[] }
  | { kind: "list"; ordered: boolean; items: Inline[][] }
  | { kind: "code"; text: string };

/** Links may only go to the web or mail. */
function safeHref(href: string): string | null {
  return /^(https?:|mailto:)/i.test(href.trim()) ? href.trim() : null;
}

export function parseInline(text: string): Inline[] {
  const out: Inline[] = [];
  let rest = text;
  const push = (node: Inline) => {
    const last = out[out.length - 1];
    if (node.kind === "text" && last?.kind === "text") last.text += node.text;
    else out.push(node);
  };
  while (rest.length > 0) {
    let match: RegExpMatchArray | null;
    if ((match = rest.match(/^`([^`]+)`/))) {
      push({ kind: "code", text: match[1] as string });
    } else if ((match = rest.match(/^\*\*(.+?)\*\*/))) {
      push({ kind: "strong", children: parseInline(match[1] as string) });
    } else if ((match = rest.match(/^\*(.+?)\*/)) || (match = rest.match(/^_(.+?)_/))) {
      push({ kind: "emphasis", children: parseInline(match[1] as string) });
    } else if ((match = rest.match(/^\[([^\]]+)\]\(([^)\s]+)\)/))) {
      const href = safeHref(match[2] as string);
      const children = parseInline(match[1] as string);
      if (href) push({ kind: "link", href, children });
      else children.forEach(push);
    } else {
      match = rest.match(/^[^`*_[]+|^[`*_[]/) as RegExpMatchArray;
      push({ kind: "text", text: match[0] });
    }
    rest = rest.slice(match[0].length);
  }
  return out;
}

export function parseMarkdown(source: string): Block[] {
  const blocks: Block[] = [];
  const lines = source.replace(/\r\n?/g, "\n").split("\n");
  let paragraph: string[] = [];
  const flush = () => {
    if (paragraph.length) blocks.push({ kind: "paragraph", children: parseInline(paragraph.join(" ")) });
    paragraph = [];
  };
  for (let i = 0; i < lines.length; i += 1) {
    const line = lines[i] as string;
    if (line.trim().startsWith("```")) {
      flush();
      const code: string[] = [];
      for (i += 1; i < lines.length && !(lines[i] as string).trim().startsWith("```"); i += 1) code.push(lines[i] as string);
      blocks.push({ kind: "code", text: code.join("\n") });
      continue;
    }
    const heading = line.match(/^(#{1,3})\s+(.*)$/);
    if (heading) {
      flush();
      blocks.push({ kind: "heading", level: (heading[1] as string).length as 1 | 2 | 3, children: parseInline(heading[2] as string) });
      continue;
    }
    const bullet = line.match(/^\s*(?:[-*]|(\d+)[.)])\s+(.*)$/);
    if (bullet) {
      flush();
      const ordered = bullet[1] !== undefined;
      const last = blocks[blocks.length - 1];
      const item = parseInline(bullet[2] as string);
      if (last?.kind === "list" && last.ordered === ordered) last.items.push(item);
      else blocks.push({ kind: "list", ordered, items: [item] });
      continue;
    }
    if (line.trim() === "") flush();
    else paragraph.push(line.trim());
  }
  flush();
  return blocks;
}
