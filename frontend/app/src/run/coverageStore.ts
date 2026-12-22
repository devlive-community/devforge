// The window's coverage report, kept current from `coverage/changed`, and the lines of the files
// the editors show.

import { toast } from "@devforge/ui";
import i18next from "i18next";
import { create } from "zustand";

import { core } from "../dfp.ts";
import { errorText, pluginErrorMessage } from "../errors.ts";
import type { CoverageReport } from "./coverage.ts";

interface CoverageStore {
  report: CoverageReport | null;
}

export const useCoverage = create<CoverageStore>()(() => ({ report: null }));

const listeners = new Set<() => void>();

/** Calls `listener` whenever the report changed; returns how to stop. */
export function onCoverage(listener: () => void): () => void {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

async function load(): Promise<void> {
  const client = await core();
  if (!client) return;
  const report = await client.request<CoverageReport | null>("coverage/get", null);
  useCoverage.setState({ report });
  for (const listener of listeners) listener();
}

export async function clearCoverage(): Promise<void> {
  try {
    const client = await core();
    await client?.request("coverage/clear", null);
  } catch (reason) {
    toast({ title: errorText(reason), tone: "danger" });
  }
}

/** Follows the window's report; `pluginOf` names the plugin whose messages word an execution's error. */
export async function connectCoverage(pluginOf: (execution: number) => string | null): Promise<void> {
  const client = await core();
  if (!client) return;
  client.subscribe("coverage/changed", (params) => {
    const { execution, error } = params as { execution: number | null; error: { code: string; params?: Record<string, unknown> } | null };
    if (!error) {
      load().catch((reason: unknown) => console.warn("coverage/get", reason));
      return;
    }
    const plugin = execution === null ? null : pluginOf(execution);
    toast({
      title: i18next.t("run.coverage.failed"),
      description: plugin ? pluginErrorMessage(plugin, error) : errorText(error),
      tone: "danger",
    });
  });
  await load().catch((reason: unknown) => console.warn("coverage/get", reason));
}
