// This window's terminals. The core runs them and keeps their output, so the panel can be
// closed and shown again without losing anything.

import { toast } from "@devforge/ui";
import { create } from "zustand";

import { core } from "../dfp.ts";
import { errorText } from "../errors.ts";

export interface TerminalInfo {
  id: number;
  title: string;
  cwd: string;
  /** Set once the shell ended. */
  exitCode: number | null;
}

interface TerminalsState {
  terminals: TerminalInfo[];
  active: number | null;
  /** The core was asked for the window's terminals. */
  loaded: boolean;
}

export const useTerminals = create<TerminalsState>()(() => ({ terminals: [], active: null, loaded: false }));

export async function terminalCall<T>(method: string, params: unknown): Promise<T> {
  const client = await core();
  if (!client) throw new Error("no core");
  return client.request<T>(method, params);
}

const report = (reason: unknown) => toast({ title: errorText(reason), tone: "danger" });

/** Starts a terminal and shows it. */
export async function newTerminal(): Promise<void> {
  try {
    const info = await terminalCall<TerminalInfo>("terminal/create", {});
    useTerminals.setState((state) => ({ terminals: [...state.terminals, info], active: info.id }));
  } catch (reason) {
    report(reason);
  }
}

/** The window's terminals from the core; a first one is started when there are none. */
export async function loadTerminals(): Promise<void> {
  if (useTerminals.getState().loaded) return;
  useTerminals.setState({ loaded: true });
  try {
    const terminals = await terminalCall<TerminalInfo[]>("terminal/list", {});
    if (terminals.length === 0) return newTerminal();
    useTerminals.setState((state) => ({
      terminals,
      active: terminals.some((t) => t.id === state.active) ? state.active : (terminals.at(-1)?.id ?? null),
    }));
  } catch (reason) {
    useTerminals.setState({ loaded: false });
    report(reason);
  }
}

/** Ends the terminal's shell and removes its tab; the neighbour becomes active. */
export function closeTerminal(id: number): void {
  useTerminals.setState((state) => {
    const index = state.terminals.findIndex((t) => t.id === id);
    const terminals = state.terminals.filter((t) => t.id !== id);
    const next = terminals[Math.min(index, terminals.length - 1)];
    return { terminals, active: state.active === id ? (next?.id ?? null) : state.active };
  });
  terminalCall("terminal/close", { id }).catch(() => {
    // Already gone.
  });
}

export function activateTerminal(id: number): void {
  useTerminals.setState({ active: id });
}

export function markExited(id: number, exitCode: number): void {
  useTerminals.setState((state) => ({
    terminals: state.terminals.map((t) => (t.id === id ? { ...t, exitCode } : t)),
  }));
}
