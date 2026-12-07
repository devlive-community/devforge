// Grammar highlighting for files: which grammar the core says a file uses, and the grammars
// themselves, loaded once per window with everything they include.

import { Registry, type RawGrammar } from "@devforge/editor";

import { core } from "../dfp.ts";

const registry = new Registry((pattern, reason) => console.warn("grammar pattern skipped", pattern, reason));
const loading = new Map<string, Promise<boolean>>();

async function load(scopeName: string): Promise<boolean> {
  if (registry.has(scopeName)) return true;
  let pending = loading.get(scopeName);
  if (!pending) {
    pending = (async () => {
      const client = await core();
      if (!client) return false;
      try {
        const { content } = await client.request<{ content: string }>("grammars/get", { scopeName });
        const raw = JSON.parse(content) as RawGrammar;
        registry.add(raw);
        // Included grammars are optional: a missing one leaves its part plain.
        await Promise.all(Registry.dependencies(raw).map((dependency) => load(dependency)));
        return true;
      } catch (reason) {
        console.warn("loading a grammar failed", scopeName, reason);
        return false;
      }
    })();
    loading.set(scopeName, pending);
  }
  return pending;
}

/** The grammar for the file at `path`, loaded, or `null` if it has none. */
export async function grammarFor(path: string): Promise<{ registry: Registry; scopeName: string } | null> {
  const client = await core();
  if (!client) return null;
  try {
    const info = await client.request<{ scopeName: string } | null>("grammars/forPath", { path });
    if (!info || !(await load(info.scopeName))) return null;
    return { registry, scopeName: info.scopeName };
  } catch (reason) {
    console.warn("finding a grammar failed", path, reason);
    return null;
  }
}
