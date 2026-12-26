// The model a session works with: the one the settings name, or one chosen for the session.

import type { AiRoute } from "../settings/schema.ts";

export interface RouteModel {
  id: string;
  title?: string;
  /** Tokens of context. */
  context?: number;
  efforts: string[];
}

/** The models there are to choose from (`aiAgent/routes`). */
export interface Routes {
  default: AiRoute | null;
  providers: { id: string; plugin: string; title: string; models: RouteModel[] }[];
}

export interface ModelOption {
  /** What tells it from the others; `""` follows the settings. */
  value: string;
  label: string;
}

/** The option standing for `route`; none for the settings' own. */
export const keyOf = (route: AiRoute | null): string => (route ? `${route.provider} ${route.model}` : "");

/** The model `key` stands for, without an effort. */
export function routeOf(key: string): AiRoute | null {
  // A provider's id has no space in it, a model's may.
  const at = key.indexOf(" ");
  return at < 0 ? null : { provider: key.slice(0, at), model: key.slice(at + 1) };
}

/** Every model, by the names `say` gives those of a plugin, and `route`, listed or not. */
export function optionsOf(routes: Routes | null, route: AiRoute | null, say: (plugin: string, text: string) => string): ModelOption[] {
  const found = (routes?.providers ?? []).flatMap((provider) =>
    provider.models.map((model) => ({
      value: keyOf({ provider: provider.id, model: model.id }),
      label: `${model.title ? say(provider.plugin, model.title) : model.id} · ${say(provider.plugin, provider.title)}`,
    })),
  );
  if (route && !found.some((option) => option.value === keyOf(route))) found.unshift({ value: keyOf(route), label: route.model });
  return found;
}

/** The efforts of the model a session with `route` works with. */
export function effortsOf(routes: Routes | null, route: AiRoute | null): string[] {
  const used = route ?? routes?.default;
  const provider = routes?.providers.find((one) => one.id === used?.provider);
  return provider?.models.find((model) => model.id === used?.model)?.efforts ?? [];
}

export interface Usage {
  input: number;
  output: number;
  cacheRead: number;
  cacheWrite: number;
}

/** All that was sent, read from the service's cache or not. */
export const sent = (usage: Usage): number => usage.input + usage.cacheRead + usage.cacheWrite;
