// How fast the model answers and how much of what it was sent its service still had.

import type { ModelRequest, Step, Tokens } from "./agentModel.ts";
import type { Draft } from "./model.ts";

/** An answer that came within less was not streamed, or is too short to tell a speed. */
const LEAST_MS = 200;

type Timed = Pick<ModelRequest, "ms" | "first" | "usage">;

/** Tokens a second between the first and the last of the answers to `requests`; those from before
 * their first token was timed, and those that came at once, do not count. */
export function speedOf(requests: readonly Timed[]): number | null {
  let tokens = 0;
  let ms = 0;
  for (const { ms: whole, first, usage } of requests) {
    if (first === undefined || !usage?.output || whole - first < LEAST_MS) continue;
    tokens += usage.output;
    ms += whole - first;
  }
  return ms > 0 ? (tokens * 1000) / ms : null;
}

/** Which share of the tokens sent came from the service's cache, from 0 to 1. */
export function cachedShare(usage: Tokens): number | null {
  const sent = usage.input + usage.cacheRead + usage.cacheWrite;
  return sent > 0 ? usage.cacheRead / sent : null;
}

/** The requests of the last task among `steps`, its sub-agents' and summaries included. */
export function lastRequests(steps: readonly Step[]): Extract<Step, { kind: "request" }>[] {
  const from = steps.map((step) => step.kind).lastIndexOf("started");
  return steps.slice(from + 1).flatMap((step) => (step.kind === "request" ? [step] : []));
}

/** How long the first token of a request took on average, in milliseconds. */
export function firstTokenOf(requests: readonly Timed[]): number | null {
  const firsts = requests.flatMap(({ first }) => (first === undefined ? [] : [first]));
  return firsts.length > 0 ? firsts.reduce((sum, one) => sum + one, 0) / firsts.length : null;
}

/** About how many tokens `text` is, while the service has not said: four letters of the Latin
 * alphabet are about one, other characters nearly one each. */
export function guessTokens(text: string): number {
  let latin = 0;
  for (let i = 0; i < text.length; i += 1) if (text.charCodeAt(i) < 0x250) latin += 1;
  return latin / 4 + (text.length - latin) * 0.8;
}

export const draftTokens = (draft: Draft): number => Object.values(draft.blocks).reduce((sum, block) => sum + guessTokens(block.text), 0);
