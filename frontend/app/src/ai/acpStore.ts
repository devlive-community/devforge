// The external agent of the window (`aiAcp/*`): the agents set up, the session going on with
// one of them, its transcript, the calls it asks about and the files it changed.

import { toast } from "@devforge/ui";
import i18next from "i18next";
import { create } from "zustand";

import { core } from "../dfp.ts";
import { errorText } from "../errors.ts";
import { applyUpdate, settle, type Item, type Update } from "./acpModel.ts";
import { call, workspace } from "./store.ts";

export interface PermissionOption {
  optionId: string;
  name: string;
  kind: "allow_once" | "allow_always" | "reject_once" | "reject_always";
}

export interface Permission {
  request: string;
  toolCall: { toolCallId?: string; title?: string | null };
  options: PermissionOption[];
}

export interface AcpSession {
  id: number;
  agent: string;
  /** The agent's own name, as it gave it. */
  title: string | null;
}

interface AcpStore {
  loaded: boolean;
  agents: string[];
  session: AcpSession | null;
  starting: boolean;
  busy: boolean;
  items: Item[];
  permissions: Permission[];
  /** Files the session changed, relative to the workspace. */
  changed: string[];
}

export const useAcp = create<AcpStore>()(() => ({
  loaded: false,
  agents: [],
  session: null,
  starting: false,
  busy: false,
  items: [],
  permissions: [],
  changed: [],
}));

async function attempt<T>(method: string, params: unknown = null): Promise<T | undefined> {
  try {
    return await call<T>(method, params);
  } catch (reason) {
    toast({ title: errorText(reason), tone: "danger" });
    return undefined;
  }
}

const mine = (session: number) => useAcp.getState().session?.id === session;

let subscribed = false;

/** Loads the agents set up and follows sessions; the agents are read again on each call. */
export async function loadAcp(): Promise<void> {
  const client = await core();
  if (!client) return;
  if (!subscribed) {
    subscribed = true;
    client.subscribe("aiAcp/update", (params) => {
      const { session, update } = params as { session: number; update: Update };
      if (mine(session)) useAcp.setState((state) => ({ items: applyUpdate(state.items, update) }));
    });
    client.subscribe("aiAcp/permission", (params) => {
      const { session, ...permission } = params as { session: number } & Permission;
      if (mine(session)) useAcp.setState((state) => ({ permissions: [...state.permissions, permission] }));
    });
    client.subscribe("aiAcp/changed", (params) => {
      const { session, path } = params as { session: number; path: string };
      if (mine(session)) {
        useAcp.setState((state) => ({ changed: state.changed.includes(path) ? state.changed : [...state.changed, path] }));
      }
    });
    client.subscribe("aiAcp/done", (params) => {
      const { session, stopReason, error } = params as { session: number; stopReason?: string; error?: unknown };
      if (!mine(session)) return;
      useAcp.setState((state) => ({ busy: false, permissions: [], items: settle(state.items) }));
      if (error) toast({ title: errorText(error), tone: "danger" });
      else if (stopReason && stopReason !== "end_turn" && stopReason !== "cancelled") {
        toast({ title: i18next.t(`ai.acp.stop.${stopReason}` as never), tone: "warning" });
      }
    });
    client.subscribe("aiAcp/closed", (params) => {
      const { session } = params as { session: number };
      if (!mine(session)) return;
      useAcp.setState((state) => ({ busy: false, permissions: [], items: settle(state.items), session: null }));
      toast({ title: i18next.t("ai.acp.closed"), tone: "warning" });
    });
  }
  const agents = await attempt<string[]>("aiAcp/agents");
  useAcp.setState({ agents: agents ?? [], loaded: true });
}

/** Starts `agent` in the workspace. */
export async function startAcp(agent: string): Promise<void> {
  const root = workspace();
  if (root === null) return;
  useAcp.setState({ starting: true });
  const started = await attempt<{ session: number; agent: string; agentInfo: { title?: string; name?: string } | null }>(
    "aiAcp/start",
    { agent, workspace: root },
  );
  useAcp.setState(
    started
      ? {
          starting: false,
          session: { id: started.session, agent, title: started.agentInfo?.title ?? started.agentInfo?.name ?? null },
          items: [],
          permissions: [],
          changed: [],
          busy: false,
        }
      : { starting: false },
  );
}

export async function promptAcp(text: string): Promise<boolean> {
  const { session } = useAcp.getState();
  if (!session) return false;
  useAcp.setState((state) => ({ busy: true, items: [...state.items, { kind: "user", text }] }));
  const sent = await attempt("aiAcp/prompt", { session: session.id, text });
  if (sent === undefined) useAcp.setState({ busy: false });
  return sent !== undefined;
}

export async function cancelAcp(): Promise<void> {
  const { session } = useAcp.getState();
  if (session) await attempt("aiAcp/cancel", { session: session.id });
  useAcp.setState({ permissions: [] });
}

export async function answerAcp(request: string, option: string | null): Promise<void> {
  const { session } = useAcp.getState();
  if (!session) return;
  useAcp.setState((state) => ({ permissions: state.permissions.filter((p) => p.request !== request) }));
  await attempt("aiAcp/answer", { session: session.id, request, option });
}

/** Takes back every change of the session. */
export async function undoAcp(): Promise<void> {
  const { session } = useAcp.getState();
  if (!session) return;
  const count = await attempt<number>("aiAcp/undo", { session: session.id });
  if (count === undefined) return;
  useAcp.setState({ changed: [] });
  toast({ title: i18next.t("ai.acp.undone", { count }), tone: "success" });
}

/** Ends the session: the agent's program stops. */
export async function stopAcp(): Promise<void> {
  const { session } = useAcp.getState();
  if (!session) return;
  await attempt("aiAcp/stop", { session: session.id });
  useAcp.setState({ session: null, busy: false, permissions: [] });
}
