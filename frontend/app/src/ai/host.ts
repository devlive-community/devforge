// The window's project and its calls to the core, for the AI's stores.

import { boot } from "../boot.ts";
import { core } from "../dfp.ts";

export function workspace(): string | null {
  const view = boot().view;
  return view.kind === "project" ? view.project.path : null;
}

export async function call<T>(method: string, params: unknown = null): Promise<T> {
  const client = await core();
  if (!client) throw new Error("no core");
  return client.request<T>(method, params);
}
