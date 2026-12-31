// The agents of other makers in the window (`aiAcp/*`): those there are, and what goes on with
// each: its session, its transcript, the calls it asks about and the files it changed.

import { toast } from "@devforge/ui";
import i18next from "i18next";
import { create } from "zustand";

import { core } from "../dfp.ts";
import { runAction } from "../editor/saving.ts";
import { errorText } from "../errors.ts";
import { applyUpdate, settle, type Item, type Update } from "./acpModel.ts";
import type { Picture } from "./images.ts";
import { tell } from "./notice.ts";
import type { Question } from "./questions.ts";
import { call, workspace } from "./store.ts";

export interface PermissionOption {
  optionId: string;
  /** Its words, unless the page is to say it. */
  name?: string;
  kind: "allow_once" | "allow_always" | "reject_once" | "reject_always";
}

export interface Permission {
  request: string;
  toolCall: { toolCallId?: string; title?: string | null };
  options: PermissionOption[];
  /** What the agent asks, when it is no call to allow. */
  questions?: Question[];
}

export interface Agent {
  id: string;
  name: string;
}

/** The models an agent offers, and the one it uses. */
export interface Models {
  current: string | null;
  list: { id: string; name: string; description?: string }[];
}

/** What a session took so far, as far as its agent tells. */
export interface Usage {
  input?: number;
  output?: number;
  used?: number;
  size?: number;
  cost?: number;
  currency?: string;
}

/** What goes on with one agent; its transcript stays when its session ends. */
export interface Talk {
  session: number | null;
  /** The agent's own name, as it gave it. */
  title: string | null;
  starting: boolean;
  busy: boolean;
  items: Item[];
  permissions: Permission[];
  /** Files the session changed, relative to the workspace, and whether that can be taken back. */
  changed: Record<string, boolean>;
  models: Models;
  /** Whether it looks at pictures; so until it says otherwise. */
  images: boolean;
  usage: Usage | null;
}

const NONE: Talk = { session: null, title: null, starting: false, busy: false, items: [], permissions: [], changed: {}, models: { current: null, list: [] }, images: true, usage: null };

interface AcpStore {
  loaded: boolean;
  agents: Agent[];
  talks: Record<string, Talk>;
}

export const useAcp = create<AcpStore>()(() => ({ loaded: false, agents: [], talks: {} }));

export const talkOf = (state: AcpStore, agent: string): Talk => state.talks[agent] ?? NONE;

function change(agent: string, next: (talk: Talk) => Partial<Talk>): void {
  useAcp.setState((state) => {
    const talk = talkOf(state, agent);
    return { talks: { ...state.talks, [agent]: { ...talk, ...next(talk) } } };
  });
}

/** Changes the talk that `session` is of, if there still is one. */
function hear(session: number, next: (talk: Talk) => Partial<Talk>): boolean {
  const agent = Object.entries(useAcp.getState().talks).find(([, talk]) => talk.session === session)?.[0];
  if (agent !== undefined) change(agent, next);
  return agent !== undefined;
}

async function attempt<T>(method: string, params: unknown = null): Promise<T | undefined> {
  try {
    return await call<T>(method, params);
  } catch (reason) {
    toast({ title: errorText(reason), tone: "danger" });
    return undefined;
  }
}

/** The name of the agent `session` is with. */
function nameOf(session: number): string | undefined {
  const { agents, talks } = useAcp.getState();
  return agents.find(({ id }) => talks[id]?.session === session)?.name;
}

let subscribed = false;

/** Loads the agents set up and follows sessions; the agents are read again on each call. */
export async function loadAcp(): Promise<void> {
  const client = await core();
  if (!client) return;
  if (!subscribed) {
    subscribed = true;
    client.subscribe("aiAcp/update", (params) => {
      const { session, update } = params as { session: number; update: Update };
      hear(session, (talk) => ({ items: applyUpdate(talk.items, update) }));
    });
    client.subscribe("aiAcp/permission", (params) => {
      const { session, ...permission } = params as { session: number } & Permission;
      if (hear(session, (talk) => ({ permissions: [...talk.permissions, permission] }))) void tell("waiting", nameOf(session));
    });
    client.subscribe("aiAcp/usage", (params) => {
      const { session, usage } = params as { session: number; usage: Usage };
      hear(session, () => ({ usage }));
    });
    client.subscribe("aiAcp/changed", (params) => {
      const { session, path, kept } = params as { session: number; path: string; kept: boolean };
      hear(session, (talk) => ({ changed: { ...talk.changed, [path]: kept && (talk.changed[path] ?? true) } }));
    });
    client.subscribe("aiAcp/done", (params) => {
      const { session, stopReason, error } = params as { session: number; stopReason?: string; error?: unknown };
      if (!hear(session, (talk) => ({ busy: false, permissions: [], items: settle(talk.items) }))) return;
      if (error) toast({ title: errorText(error), tone: "danger" });
      else if (stopReason && stopReason !== "end_turn" && stopReason !== "cancelled") {
        toast({ title: i18next.t(`ai.acp.stop.${stopReason}` as never), tone: "warning" });
      }
    });
    client.subscribe("aiAcp/closed", (params) => {
      const { session } = params as { session: number };
      if (hear(session, (talk) => ({ session: null, busy: false, permissions: [], items: settle(talk.items) }))) {
        toast({ title: i18next.t("ai.acp.closed"), tone: "warning" });
      }
    });
  }
  const agents = await attempt<Agent[]>("aiAcp/agents");
  useAcp.setState({ agents: agents ?? [], loaded: true });
}

/** Starts `agent` in the workspace; what was said before goes. */
async function start(agent: string, resume?: string): Promise<number | null> {
  const root = workspace();
  if (root === null) return null;
  change(agent, () => ({ ...NONE, starting: true }));
  const started = await attempt<{ session: number; history: Update[]; agentInfo: { title?: string; name?: string } | null; models: Models; images: boolean }>("aiAcp/start", {
    agent,
    workspace: root,
    resume,
  });
  change(agent, () => ({
    starting: false,
    session: started?.session ?? null,
    items: settle((started?.history ?? []).reduce(applyUpdate, [])),
    ...(started ? { models: started.models, images: started.images } : {}),
    title: started?.agentInfo?.title ?? started?.agentInfo?.name ?? null,
  }));
  return started?.session ?? null;
}

/** An earlier conversation with an agent. */
export interface Earlier {
  id: string;
  title: string;
  /** Milliseconds since 1970, or a date in ISO 8601. */
  updated: number | string | null;
}

/** The earlier conversations with `agent` in this project; undefined when they could not be read. */
export async function earlierTalks(agent: string): Promise<Earlier[] | undefined> {
  const root = workspace();
  return root === null ? [] : attempt<Earlier[]>("aiAcp/history", { agent, workspace: root });
}

/** Ends what goes on with `agent` and takes up conversation `id` again. */
export async function resumeAcp(agent: string, id: string): Promise<void> {
  await stopAcp(agent);
  await start(agent, id);
}

/** The models `agent` offers, starting it first when it does not run; undefined when it cannot. */
export async function modelsOf(agent: string): Promise<Models | undefined> {
  if (talkOf(useAcp.getState(), agent).session === null && (await start(agent)) === null) return undefined;
  return talkOf(useAcp.getState(), agent).models;
}

/** Has `agent` go on with `model`, now and in the sessions to come. */
export async function chooseModel(agent: string, model: string): Promise<void> {
  const { session } = talkOf(useAcp.getState(), agent);
  if (session === null || (await attempt("aiAcp/model", { session, model })) === undefined) return;
  change(agent, ({ models }) => ({ models: { ...models, current: model } }));
}

/** Sends `text` with `images` to `agent`, starting it first when it does not run. */
export async function promptAcp(agent: string, text: string, images: Picture[] = []): Promise<boolean> {
  const session = talkOf(useAcp.getState(), agent).session ?? (await start(agent));
  if (session === null) return false;
  // It reads the files on the disk.
  await runAction("platform.saveAll", () => call("actions/run", { id: "platform.saveAll" })).catch(() => undefined);
  const { items } = talkOf(useAcp.getState(), agent);
  change(agent, () => ({ busy: true, items: [...items, { kind: "user", text, pictures: images }] }));
  const sent = await attempt("aiAcp/prompt", { session, text, images });
  if (sent === undefined) change(agent, () => ({ busy: false, items }));
  return sent !== undefined;
}

export async function cancelAcp(agent: string): Promise<void> {
  const { session } = talkOf(useAcp.getState(), agent);
  if (session !== null) await attempt("aiAcp/cancel", { session });
  change(agent, () => ({ permissions: [] }));
}

export async function answerAcp(agent: string, request: string, option: string | null): Promise<void> {
  const { session } = talkOf(useAcp.getState(), agent);
  if (session === null) return;
  change(agent, (talk) => ({ permissions: talk.permissions.filter((p) => p.request !== request) }));
  await attempt("aiAcp/answer", { session, request, option });
}

/** Answers the questions of `request`: a list for each, empty when skipped. */
export async function replyAcp(agent: string, request: string, answers: string[][]): Promise<void> {
  const { session } = talkOf(useAcp.getState(), agent);
  if (session === null) return;
  change(agent, (talk) => ({ permissions: talk.permissions.filter((p) => p.request !== request) }));
  await attempt("aiAcp/answer", { session, request, answers });
}

/** Takes back every change of the session that can be. */
export async function undoAcp(agent: string): Promise<void> {
  const { session } = talkOf(useAcp.getState(), agent);
  if (session === null) return;
  const count = await attempt<number>("aiAcp/undo", { session });
  if (count === undefined) return;
  change(agent, (talk) => ({ changed: Object.fromEntries(Object.entries(talk.changed).filter(([, kept]) => !kept)) }));
  toast({ title: i18next.t("ai.acp.undone", { count }), tone: "success" });
}

/** Ends the session: the agent's program stops. */
export async function stopAcp(agent: string): Promise<void> {
  const { session } = talkOf(useAcp.getState(), agent);
  if (session !== null) await attempt("aiAcp/stop", { session });
  change(agent, () => NONE);
}
