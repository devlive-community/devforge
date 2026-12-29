// The MCP servers of the workspace (`aiMcp/*`): what became of each, for the dialog that lists
// them. Fetched before the dialog opens.

import { toast } from "@devforge/ui";
import type { DfpError } from "@devforge/protocol";
import i18next from "i18next";
import { create } from "zustand";

import { errorText } from "../errors.ts";
import { call, workspace } from "./store.ts";

export type McpState =
  | { state: "connected"; server: string | null; tools: string[]; resources: number; prompts: number }
  | { state: "failed"; error: { code: string; params?: Record<string, unknown> } }
  | { state: "disabled" }
  | { state: "idle" };

export type McpServer = {
  name: string;
  origin: "settings" | "project";
  kind: "stdio" | "http" | "";
  signedIn: boolean;
} & McpState;

interface McpStore {
  /** The servers while the dialog is open. */
  servers: McpServer[] | null;
  busy: boolean;
  /** The server the user signs in to in their browser. */
  signing: string | null;
}

export const useMcp = create<McpStore>()(() => ({ servers: null, busy: false, signing: null }));

async function ask(method: string, params: Record<string, unknown>): Promise<McpServer[] | undefined> {
  const root = workspace();
  if (root === null) return undefined;
  try {
    return await call<McpServer[]>(method, { workspace: root, ...params });
  } catch (reason) {
    toast({ title: errorText(reason), tone: "danger" });
    return undefined;
  }
}

/** Fetches the servers and opens the dialog. */
export async function openMcp(): Promise<void> {
  const servers = await ask("aiMcp/servers", { connect: false });
  if (servers) useMcp.setState({ servers });
}

export function closeMcp(): void {
  stopSignIn();
  useMcp.setState({ servers: null, busy: false });
}

/** Connects `name` again, or every server; the list shows what became of them. */
export async function restartMcp(name?: string): Promise<void> {
  useMcp.setState({ busy: true });
  const servers = await ask("aiMcp/restart", name === undefined ? {} : { name });
  useMcp.setState((state) => ({ busy: false, servers: state.servers === null ? null : (servers ?? state.servers) }));
}

let signIns = 0;

/** Has the user sign in to `name` in their browser; the list shows what became of it. */
export async function signIn(name: string): Promise<void> {
  const root = workspace();
  if (root === null) return;
  const own = ++signIns;
  useMcp.setState({ signing: name });
  try {
    const servers = await call<McpServer[]>("aiMcp/signIn", {
      workspace: root,
      name,
      done: i18next.t("ai.mcp.signedInPage"),
      failed: i18next.t("ai.mcp.notSignedInPage"),
    });
    useMcp.setState((state) => (state.servers === null ? {} : { servers }));
  } catch (reason) {
    if ((reason as DfpError).code !== "cancelled") toast({ title: errorText(reason), tone: "danger" });
  }
  // One that was stopped may end after the next has begun.
  if (own === signIns) useMcp.setState({ signing: null });
}

export function stopSignIn(): void {
  if (useMcp.getState().signing === null) return;
  useMcp.setState({ signing: null });
  void call("aiMcp/stopSignIn", {}).catch(() => undefined);
}

export async function signOut(name: string): Promise<void> {
  useMcp.setState({ busy: true });
  const servers = await ask("aiMcp/signOut", { name });
  useMcp.setState((state) => ({ busy: false, servers: state.servers === null ? null : (servers ?? state.servers) }));
}
