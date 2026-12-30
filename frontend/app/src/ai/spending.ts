// The question the core asks when a limit the user set is reached (`ai_spending.rs`): a call
// of no tool, which the user answers as they approve one.

/** The name of that call. */
const ASKED = "spending_limit";

export const asksLimit = (name: string): boolean => name === ASKED;

export interface Limit {
  span: "session" | "day";
  /** Of an amount of money, `""` for prices without one; null for tokens. */
  currency: string | null;
  spent: number;
  limit: number;
}

export function limitOf(input: unknown): Limit {
  const { span, currency, spent, limit } = (input ?? {}) as Partial<Limit>;
  return { span: span === "day" ? "day" : "session", currency: currency ?? null, spent: spent ?? 0, limit: limit ?? 0 };
}
