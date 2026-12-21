// The MCP servers of the workspace (`aiMcp/*`): what became of each, for the dialog that lists
// them. Fetched before the dialog opens.

import { toast } from "@devforge/ui";
import { create } from "zustand";

import { errorText } from "../errors.ts";
import { call, workspace } from "./store.ts";

export type McpState =
  | { state: "connected"; server: string | null; tools: string[] }
  | { state: "failed"; error: { code: string; params?: Record<string, unknown> } }
  | { state: "disabled" }
  | { state: "idle" };

export type McpServer = {
  name: string;
  origin: "settings" | "project";
  kind: "stdio" | "http" | "";
} & McpState;

interface McpStore {
  /** The servers while the dialog is open. */
  servers: McpServer[] | null;
  busy: boolean;
}

export const useMcp = create<McpStore>()(() => ({ servers: null, busy: false }));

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
  useMcp.setState({ servers: null, busy: false });
}

/** Connects `name` again, or every server; the list shows what became of them. */
export async function restartMcp(name?: string): Promise<void> {
  useMcp.setState({ busy: true });
  const servers = await ask("aiMcp/restart", name === undefined ? {} : { name });
  useMcp.setState((state) => ({ busy: false, servers: state.servers === null ? null : (servers ?? state.servers) }));
}
