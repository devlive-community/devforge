// The chat's pure parts: messages built from streamed deltas (crates/ai/devforge-ai/src/model.rs)
// and mentions read from a question.

export type Block =
  | { type: "text"; text: string }
  | { type: "thinking"; text: string; signature?: string | null; data?: string | null }
  | { type: "toolUse"; id: string; name: string; input: unknown }
  | { type: "toolResult"; toolUseId: string; content: string; isError?: boolean; pictures?: { mediaType: string; data: string }[] }
  | { type: "image"; mediaType: string; data: string }
  | { type: "opaque"; provider: string; data: unknown };

export type Delta =
  | { type: "start"; model: string }
  | { type: "text"; index: number; text: string }
  | { type: "thinking"; index: number; text: string }
  | { type: "thinkingData"; index: number; [key: string]: unknown }
  | { type: "toolUseStart"; index: number; id: string; name: string }
  | { type: "toolInput"; index: number; json: string }
  | { type: "blockEnd"; index: number }
  | { type: "usage"; usage: unknown }
  | { type: "stop"; reason: string }
  | { type: "fallback"; index: number; from: string; to: string };

/** An answer being written: its blocks by index, as far as they came. */
export interface Draft {
  model: string | null;
  blocks: Record<number, { kind: "text" | "thinking" | "tool"; text: string; name?: string }>;
  fellBackFrom: string | null;
}

export const EMPTY_DRAFT: Draft = { model: null, blocks: {}, fellBackFrom: null };

/** `draft` with `delta` taken in. */
export function apply(draft: Draft, delta: Delta): Draft {
  const blocks = { ...draft.blocks };
  const grow = (index: number, kind: "text" | "thinking" | "tool", text: string, name?: string) => {
    const block = blocks[index];
    blocks[index] = block ? { ...block, text: block.text + text } : { kind, text, ...(name === undefined ? {} : { name }) };
  };
  switch (delta.type) {
    case "start":
      return { ...draft, model: delta.model };
    case "text":
      grow(delta.index, "text", delta.text);
      return { ...draft, blocks };
    case "thinking":
      grow(delta.index, "thinking", delta.text);
      return { ...draft, blocks };
    case "toolUseStart":
      grow(delta.index, "tool", "", delta.name);
      return { ...draft, blocks };
    case "toolInput":
      grow(delta.index, "tool", delta.json);
      return { ...draft, blocks };
    case "fallback": {
      // What the declining model wrote after the mark is gone; its text before stays.
      const kept = Object.fromEntries(
        Object.entries(blocks).filter(([index, block]) => Number(index) < delta.index && block.kind === "text"),
      );
      return { model: delta.to, blocks: kept, fellBackFrom: draft.fellBackFrom ?? delta.from };
    }
    default:
      return draft;
  }
}

/** The draft's blocks in order. */
export function draftBlocks(draft: Draft): Block[] {
  return Object.entries(draft.blocks)
    .sort(([a], [b]) => Number(a) - Number(b))
    .map(([, block]): Block =>
      block.kind === "thinking"
        ? { type: "thinking", text: block.text }
        : block.kind === "tool"
          ? { type: "toolUse", id: "", name: block.name ?? "", input: block.text }
          : { type: "text", text: block.text },
    );
}

export interface Mention {
  mention: string;
  argument?: string;
  /** What follows a mention written without an argument: `@file a.yml ok?` may mean `a.yml`. */
  after?: string;
}

/**
 * The mentions of `text` among `known` kinds: `@file:src/a.rs:3-9`, `@symbol:Foo`,
 * `@selection`. The question keeps them as written. A mention may follow any text but a word
 * written in Latin letters or a path (so `me@file` is no mention, `看看@selection` and
 * `地方。@selection` are), and punctuation closing a sentence is not part of its argument.
 * The colon may be a Chinese one. Without an argument, the rest of the line up to the next
 * mention is told as `after`: only the core knows whether it names something.
 */
export function mentionsOf(text: string, known: readonly string[]): Mention[] {
  const found: Mention[] = [];
  const pattern = /(?<![A-Za-z0-9_.\-/@])@([a-z][a-z0-9-]*)(?:[:：]([^\s，。、；：！？（）【】「」『』]+)|[:：]?[ \t]+([^\n@]+))?/g;
  for (const match of text.matchAll(pattern)) {
    const [, mention, written, rest] = match;
    if (!mention || !known.includes(mention)) continue;
    const argument = written?.replace(/[,.;:!?)\]]+$/, "");
    const after = rest?.trim();
    found.push({ mention, ...(argument ? { argument } : {}), ...(after ? { after } : {}) });
  }
  return found;
}

/** The text of a user's message without the context the platform put before it. */
export function questionText(blocks: Block[]): string {
  const texts = blocks.filter((b): b is Extract<Block, { type: "text" }> => b.type === "text").map((b) => b.text);
  return texts.filter((t) => !t.startsWith("<context ")).join("\n");
}
