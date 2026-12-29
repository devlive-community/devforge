// The transcript of an external agent's session, folded from the protocol's `session/update`
// notifications: messages and thoughts joined from their chunks, tool calls kept up to date,
// and the agent's plan.

import type { Picture } from "./images.ts";

export interface ToolContent {
  type: "content" | "diff" | "terminal";
  content?: { type: string; text?: string };
  path?: string;
  oldText?: string | null;
  newText?: string;
}

export type Item =
  | { kind: "user"; text: string; pictures?: Picture[] }
  | { kind: "message"; id: string | null; text: string; thought: boolean }
  | {
      kind: "tool";
      id: string;
      title: string;
      toolKind: string;
      status: "pending" | "in_progress" | "completed" | "failed";
      content: ToolContent[];
    }
  | { kind: "plan"; entries: { content: string; status: string; priority: string }[] };

export type Update = { sessionUpdate: string } & Record<string, unknown>;

/** The text of a content block; what is not text is named. */
export function textOf(block: unknown): string {
  const b = (block ?? {}) as { type?: string; text?: string; uri?: string; name?: string };
  if (b.type === "text") return b.text ?? "";
  if (b.type === "resource_link") return b.name ?? b.uri ?? "";
  return b.type ? `[${b.type}]` : "";
}

function chunk(items: Item[], update: Update, thought: boolean): Item[] {
  const id = typeof update.messageId === "string" ? update.messageId : null;
  const text = textOf(update.content);
  const last = items[items.length - 1];
  if (last?.kind === "message" && last.thought === thought && last.id === id) {
    return [...items.slice(0, -1), { ...last, text: last.text + text }];
  }
  return [...items, { kind: "message", id, text, thought }];
}

/** `items` after `update`; one not known leaves them. */
export function applyUpdate(items: Item[], update: Update): Item[] {
  switch (update.sessionUpdate) {
    case "agent_message_chunk":
      return chunk(items, update, false);
    case "agent_thought_chunk":
      return chunk(items, update, true);
    case "user_message_chunk": {
      const last = items[items.length - 1];
      const text = textOf(update.content);
      return last?.kind === "user"
        ? [...items.slice(0, -1), { kind: "user", text: last.text + text }]
        : [...items, { kind: "user", text }];
    }
    case "tool_call":
    case "tool_call_update": {
      const id = String(update.toolCallId ?? "");
      const at = items.findIndex((i) => i.kind === "tool" && i.id === id);
      const before: Extract<Item, { kind: "tool" }> =
        at >= 0
          ? (items[at] as Extract<Item, { kind: "tool" }>)
          : { kind: "tool", id, title: "", toolKind: "other", status: "pending", content: [] };
      const next = {
        ...before,
        title: typeof update.title === "string" ? update.title : before.title,
        toolKind: typeof update.kind === "string" ? update.kind : before.toolKind,
        status: typeof update.status === "string" ? (update.status as typeof before.status) : before.status,
        content: Array.isArray(update.content) ? (update.content as ToolContent[]) : before.content,
      };
      return at >= 0 ? items.map((item, i) => (i === at ? next : item)) : [...items, next];
    }
    case "plan": {
      const entries = Array.isArray(update.entries) ? (update.entries as Extract<Item, { kind: "plan" }>["entries"]) : [];
      const at = items.findIndex((i) => i.kind === "plan");
      const plan: Item = { kind: "plan", entries };
      return at >= 0 ? items.map((item, i) => (i === at ? plan : item)) : [...items, plan];
    }
    default:
      return items;
  }
}

/** A turn that ends leaves no call running: those not finished count as failed. */
export function settle(items: Item[]): Item[] {
  return items.map((item) =>
    item.kind === "tool" && (item.status === "pending" || item.status === "in_progress") ? { ...item, status: "failed" } : item,
  );
}
