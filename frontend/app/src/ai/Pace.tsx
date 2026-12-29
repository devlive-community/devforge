// How fast the model answers and how much came from its service's cache.

import { useRef } from "react";
import { useTranslation } from "react-i18next";

import type { ModelRequest, Tokens } from "./agentModel.ts";
import type { Draft } from "./model.ts";
import { cachedShare, draftTokens, firstTokenOf, speedOf } from "./pace.ts";

/** Less time tells no speed yet. */
const SOON_MS = 1000;

/** Texts for the numbers. */
export function usePaceTexts() {
  const { t, i18n } = useTranslation();
  const number = new Intl.NumberFormat(i18n.language, { maximumFractionDigits: 1 });
  const share = new Intl.NumberFormat(i18n.language, { style: "percent", maximumFractionDigits: 0 });
  return {
    speed: (value: number) => t("ai.pace.speed", { speed: number.format(value >= 10 ? Math.round(value) : value) }),
    cached: (value: number) => t("ai.pace.cached", { share: share.format(value) }),
    first: (ms: number) => t("ai.pace.first", { seconds: number.format(ms / 1000) }),
    share: (value: number) => share.format(value),
  };
}

type Asked = readonly Pick<ModelRequest, "ms" | "first" | "usage">[];

/** The speed, the wait and the cache's share of `requests`, which took `usage`, each in words. */
export function paceParts(texts: ReturnType<typeof usePaceTexts>, requests: Asked, usage: Tokens): string[] {
  const [speed, first, cached] = [speedOf(requests), firstTokenOf(requests), cachedShare(usage)];
  return [speed === null ? null : texts.speed(speed), first === null ? null : texts.first(first), cached === null ? null : texts.cached(cached)].filter((part) => part !== null);
}

/** What `paceParts` tells. */
export function PaceText({ requests, usage }: { requests: Asked; usage: Tokens }) {
  const { t } = useTranslation();
  const parts = paceParts(usePaceTexts(), requests, usage);
  if (parts.length === 0) return null;
  return (
    <span className="tabular-nums" title={t("ai.pace.hint")}>
      {parts.join(" · ")}
    </span>
  );
}

/** About how fast the answer `draft` is coming, while it does. */
export function LivePace({ draft }: { draft: Draft | null }) {
  const { t } = useTranslation();
  const texts = usePaceTexts();
  const began = useRef<{ at: number; tokens: number; seen: number; speed: number | null } | null>(null);
  const tokens = draft ? draftTokens(draft) : 0;
  // A new answer has less than the one before.
  if (tokens === 0 || (began.current && tokens < began.current.seen)) began.current = null;
  if (tokens === 0) return null;
  if (began.current?.seen !== tokens) {
    const now = performance.now();
    const { at, tokens: before } = began.current ?? { at: now, tokens };
    // Only more text changes it: while a tool runs, the last speed stays.
    began.current = { at, tokens: before, seen: tokens, speed: now - at < SOON_MS ? null : ((tokens - before) * 1000) / (now - at) };
  }
  if (began.current.speed === null) return null;
  return (
    <span className="tabular-nums" title={t("ai.pace.liveHint")}>
      {t("ai.pace.about", { speed: texts.speed(began.current.speed) })}
    </span>
  );
}
