// Commands of plugins' UI modules (`plugin/command {plugin, command, args}`): a menu action of
// a plugin named one of the plugin's own commands that no code registered. A command
// `<plugin>.<window>.<name>` opens the plugin's tool window `<plugin>.<window>` first; a
// command no module takes yet waits a while for one to mount and take it.

import { core } from "../dfp.ts";
import { toolWindowOf } from "./commandWindow.ts";
import { useWorkbench } from "./store.ts";

/** How long a command waits for a module to take it. */
const WAIT_MS = 15_000;

type Handler = (args: unknown) => void;

const handlers = new Map<string, Set<Handler>>();
const waiting = new Map<string, { args: unknown; at: number }>();

/** Lets `handler` take `command`; a command waiting for it is handed over at once. */
export function onPluginCommand(command: string, handler: Handler): () => void {
  const set = handlers.get(command) ?? new Set<Handler>();
  set.add(handler);
  handlers.set(command, set);
  const pending = waiting.get(command);
  if (pending) {
    waiting.delete(command);
    if (Date.now() - pending.at <= WAIT_MS) handler(pending.args);
  }
  return () => {
    set.delete(handler);
    if (set.size === 0) handlers.delete(command);
  };
}

/** Hands `command` to the modules that take it, opening the tool window it names. */
export function deliverPluginCommand(plugin: string, command: string, args: unknown): void {
  const { toolWindows, layout, setLayout } = useWorkbench.getState();
  const id = toolWindowOf(plugin, command, toolWindows);
  const window = toolWindows.find((w) => w.id === id);
  if (window && layout[window.anchor].open !== window.id) {
    setLayout({ ...layout, [window.anchor]: { ...layout[window.anchor], open: window.id } });
  }
  const set = handlers.get(command);
  if (set && set.size > 0) {
    for (const handler of set) handler(args);
  } else {
    waiting.set(command, { args, at: Date.now() });
  }
}

export async function connectPluginCommands(): Promise<void> {
  const client = await core();
  client?.subscribe("plugin/command", (params) => {
    const { plugin, command, args } = (params ?? {}) as { plugin?: string; command?: string; args?: unknown };
    if (typeof plugin === "string" && typeof command === "string") deliverPluginCommand(plugin, command, args ?? null);
  });
}
