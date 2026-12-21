// The AI chat of the window: its conversations (`aiChat/*`), the answer being written
// (`aiChat/delta`, `aiChat/done`) and the mentions there are (`ai/mentions`).

import { toast } from "@devforge/ui";
import { create } from "zustand";

import { boot } from "../boot.ts";
import { core } from "../dfp.ts";
import { errorText } from "../errors.ts";
import { loadNamespaces } from "../i18n.ts";
import { activeTab } from "../editor/layout.ts";
import { activeCommands, useEditor } from "../editor/store.ts";
import { EMPTY_DRAFT, apply, mentionsOf, type Block, type Delta, type Draft } from "./model.ts";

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

export interface MentionKind {
  mention: string;
  title: string;
  plugin?: string;
  client: boolean;
  argument?: string;
  network: boolean;
}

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

export function workspace(): string | null {
  const view = boot().view;
  return view.kind === "project" ? view.project.path : null;
}

export async function call<T>(method: string, params: unknown = null): Promise<T> {
  const client = await core();
  if (!client) throw new Error("no core");
  return client.request<T>(method, params);
}

async function attempt<T>(method: string, params: unknown = null): Promise<T | undefined> {
  try {
    return await call<T>(method, params);
  } catch (reason) {
    toast({ title: errorText(reason), tone: "danger" });
    return undefined;
  }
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
    attempt<MentionKind[]>("ai/mentions"),
    attempt<Route | null>("aiChat/route", { workspace: workspace() }),
  ]);
  if (mentions) {
    await loadNamespaces(client, [...new Set(mentions.flatMap((m) => (m.plugin ? [m.plugin] : [])))]);
  }
  await refreshConversations();
  useChat.setState({ mentions: mentions ?? [], route: route ?? null, loaded: true });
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

/** The active editor's selection as a piece of context, if there is one. */
function selectionItem(): Record<string, unknown> | null {
  const tab = activeTab(useEditor.getState().layout);
  const selection = activeCommands()?.selection();
  const path = tab?.document.path;
  if (!selection || !path) return null;
  const root = workspace();
  const relative = root && path.startsWith(root) ? path.slice(root.length).replace(/^[\\/]+/, "") : path;
  return {
    kind: "selection",
    title: relative,
    text: selection.text,
    origin: { path: relative, lines: [selection.from + 1, selection.to + 1] },
    priority: "focus",
  };
}

/** Asks `text` in the conversation shown. Returns whether it was sent. */
export async function ask(text: string): Promise<boolean> {
  const { current, mentions } = useChat.getState();
  const known = mentions.filter((m) => !m.client).map((m) => m.mention);
  const items: Record<string, unknown>[] = [];
  if (mentionsOf(text, ["selection"]).length > 0) {
    const selection = selectionItem();
    if (selection) items.push(selection);
  }
  const sent = await attempt<{ conversation: number; message: number; meta: Record<string, unknown> }>("aiChat/send", {
    conversation: current,
    workspace: workspace(),
    text,
    mentions: mentionsOf(text, known),
    items,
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
