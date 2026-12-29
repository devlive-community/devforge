// What sessions cost, by the prices the user gave for models (`ai.prices`). Services do not tell
// their prices, so nothing is shown for a model without one.

import type { ModelRequest, Step, Tokens } from "./agentModel.ts";

/** For a million tokens. */
export interface Price {
  input: number;
  /** Input the service had in its cache; as other input when not given. */
  cached?: number;
  output: number;
  currency?: string;
}

/** The prices by `<provider> <model>`. */
export function pricesOf(value: unknown): Record<string, Price> {
  if (!value || typeof value !== "object" || Array.isArray(value)) return {};
  return Object.fromEntries(
    Object.entries(value).filter((entry): entry is [string, Price] => {
      const price = entry[1] as Partial<Price> | null;
      return typeof price?.input === "number" && typeof price.output === "number";
    }),
  );
}

/** The amount typed; undefined for none, null when it is no price. */
export function amountOf(text: string): number | null | undefined {
  const typed = text.trim().replace(",", ".");
  if (!typed) return undefined;
  return /^\d+(\.\d+)?$|^\.\d+$/.test(typed) ? Number(typed) : null;
}

const costOf = (tokens: Tokens, price: Price): number =>
  ((tokens.input + tokens.cacheWrite) * price.input + tokens.cacheRead * (price.cached ?? price.input) + tokens.output * price.output) / 1_000_000;

function priceOf(request: ModelRequest, prices: Record<string, Price>): Price | undefined {
  if (request.provider) return prices[`${request.provider} ${request.model}`];
  // Sessions of before do not say whose model it was.
  const [found, ...others] = Object.entries(prices).filter(([key]) => key.endsWith(` ${request.model}`));
  return others.length ? undefined : found?.[1];
}

/** What the requests among `steps` cost by currency; null when a model among them has no price. */
export function spentOn(steps: readonly Step[], prices: Record<string, Price>): Map<string, number> | null {
  const spent = new Map<string, number>();
  for (const step of steps) {
    if (step.kind !== "request" || !step.usage) continue;
    const price = priceOf(step, prices);
    if (!price) return null;
    const currency = price.currency ?? "";
    spent.set(currency, (spent.get(currency) ?? 0) + costOf(step.usage, price));
  }
  return spent.size ? spent : null;
}

/** `¥0.42 + $0.1`, small amounts with enough digits to tell. */
export function moneyText(spent: ReadonlyMap<string, number>, locale: string): string {
  return [...spent]
    .map(([currency, amount]) => {
      const digits = amount > 0 && amount < 0.01 ? { maximumSignificantDigits: 2 } : { minimumFractionDigits: 2, maximumFractionDigits: 2 };
      return `${currency}${new Intl.NumberFormat(locale, digits).format(amount)}`;
    })
    .join(" + ");
}

/** `amount` of the currency with the code `code`, such as `USD`. */
export function coinText(amount: number, code: string, locale: string): string {
  const digits = amount > 0 && amount < 0.01 ? { maximumSignificantDigits: 2 } : {};
  try {
    return new Intl.NumberFormat(locale, { style: "currency", currency: code, currencyDisplay: "narrowSymbol", ...digits }).format(amount);
  } catch {
    // Not a code there is.
    return `${amount} ${code}`;
  }
}

/** The tokens of the requests among `steps`: of all, and of the last task. */
export function usageOf(steps: readonly Step[]): { last: Tokens; total: Tokens } {
  const none = (): Tokens => ({ input: 0, output: 0, cacheRead: 0, cacheWrite: 0 });
  const total = none();
  let last = none();
  for (const step of steps) {
    if (step.kind === "started") last = none();
    if (step.kind !== "request" || !step.usage) continue;
    for (const key of ["input", "output", "cacheRead", "cacheWrite"] as const) {
      total[key] += step.usage[key];
      last[key] += step.usage[key];
    }
  }
  return { last, total };
}
