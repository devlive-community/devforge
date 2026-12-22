// The AI chat of the window: its conversations (`aiChat/*`), the answer being written
// (`aiChat/delta`, `aiChat/done`) and the mentions there are (`ai/mentions`).

import { toast } from "@devforge/ui";
import { create } from "zustand";

import { core } from "../dfp.ts";
import { errorText } from "../errors.ts";
import { loadNamespaces } from "../i18n.ts";
import { contextOf, type MentionKind } from "./context.ts";
import { call, workspace } from "./host.ts";
import { EMPTY_DRAFT, apply, type Block, type Delta, type Draft } from "./model.ts";

export interface Conversation {
  id: number;
  title: string;
  workspace: string | null;
  updated: number;
}

export interface ChatMessage {
  id: number;
  role: "user" | "assistant";
  content: Block[];
  meta: Record<string, unknown> | null;
  at: number;
}

export { call, workspace };
export type { MentionKind };

export interface Route {
  provider: string;
  model: string;
  effort?: string;
}

interface ChatStore {
  conversations: Conversation[];
  /** The conversation shown; none for a new one. */
  current: number | null;
  messages: ChatMessage[];
  /** The answer being written in the conversation shown. */
  draft: Draft | null;
  /** Conversations whose answer is being written. */
  running: number[];
  mentions: MentionKind[];
  /** The chat role's model; null when none is chosen. */
  route: Route | null;
  loaded: boolean;
  /** Whether the request log is open. */
  auditOpen: boolean;
}

export const useChat = create<ChatStore>()(() => ({
  conversations: [],
  current: null,
  messages: [],
  draft: null,
  running: [],
  mentions: [],
  route: null,
  loaded: false,
  auditOpen: false,
}));

async function attempt<T>(method: string, params: unknown = null): Promise<T | undefined> {
  try {
    return await call<T>(method, params);
  } catch (reason) {
    toast({ title: errorText(reason), tone: "danger" });
    return undefined;
  }
}

/** The mentions there are, with the texts of the plugins answering them loaded. */
export async function mentionKinds(): Promise<MentionKind[]> {
  const kinds = (await attempt<MentionKind[]>("ai/mentions")) ?? [];
  const client = await core();
  if (client) await loadNamespaces(client, [...new Set(kinds.flatMap((m) => (m.plugin ? [m.plugin] : [])))]);
  return kinds;
}

let subscribed = false;

/** Loads the conversations, the mentions and the model, and follows answers; once. */
export async function loadChat(): Promise<void> {
  const client = await core();
  if (!client) return;
  if (!subscribed) {
    subscribed = true;
    client.subscribe("aiChat/delta", (params) => {
      const { conversation, delta } = params as { conversation: number; delta: Delta };
      useChat.setState((state) => ({
        running: state.running.includes(conversation) ? state.running : [...state.running, conversation],
        draft: state.current === conversation ? apply(state.draft ?? EMPTY_DRAFT, delta) : state.draft,
      }));
    });
    client.subscribe("aiChat/done", (params) => {
      const { conversation, message, error } = params as {
        conversation: number;
        message: ChatMessage | null;
        error: unknown;
      };
      useChat.setState((state) => ({
        running: state.running.filter((id) => id !== conversation),
        draft: state.current === conversation ? null : state.draft,
        messages: state.current === conversation && message ? [...state.messages, message] : state.messages,
      }));
      if (error) toast({ title: errorText(error), tone: "danger" });
      void refreshConversations();
    });
  }
  const [mentions, route] = await Promise.all([
    mentionKinds(),
    attempt<Route | null>("aiChat/route", { workspace: workspace() }),
  ]);
  await refreshConversations();
  useChat.setState({ mentions, route: route ?? null, loaded: true });
}

export async function refreshConversations(): Promise<void> {
  const conversations = await attempt<Conversation[]>("aiChat/list", { workspace: workspace() });
  if (conversations) useChat.setState({ conversations });
}

export async function refreshRoute(): Promise<void> {
  const route = await attempt<Route | null>("aiChat/route", { workspace: workspace() });
  useChat.setState({ route: route ?? null });
}

export async function openConversation(id: number | null): Promise<void> {
  if (id === null) {
    useChat.setState({ current: null, messages: [], draft: null });
    return;
  }
  const messages = await attempt<ChatMessage[]>("aiChat/messages", { id });
  if (messages) useChat.setState({ current: id, messages, draft: null });
}

/** Asks `text` in the conversation shown. Returns whether it was sent. */
export async function ask(text: string): Promise<boolean> {
  const { current, mentions } = useChat.getState();
  const context = contextOf(text, mentions);
  if (!context) return false;
  const sent = await attempt<{ conversation: number; message: number; meta: Record<string, unknown> }>("aiChat/send", {
    conversation: current,
    workspace: workspace(),
    text,
    ...context,
  });
  if (!sent) return false;
  const question: ChatMessage = {
    id: sent.message,
    role: "user",
    content: [{ type: "text", text }],
    meta: sent.meta,
    at: Date.now(),
  };
  useChat.setState((state) => ({
    current: sent.conversation,
    messages: state.current === sent.conversation ? [...state.messages, question] : [question],
    draft: EMPTY_DRAFT,
    running: [...state.running, sent.conversation],
  }));
  void refreshConversations();
  return true;
}

export async function stop(): Promise<void> {
  const { current } = useChat.getState();
  if (current !== null) await attempt("aiChat/stop", { id: current });
}

export async function deleteConversation(id: number): Promise<void> {
  if ((await attempt("aiChat/delete", { id })) === undefined) return;
  if (useChat.getState().current === id) await openConversation(null);
  await refreshConversations();
}

export function setAuditOpen(open: boolean): void {
  useChat.setState({ auditOpen: open });
}
