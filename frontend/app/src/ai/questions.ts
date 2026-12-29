// Questions agents ask the user (crates/app/devforge-desktop/src/ai_questions.rs).

import type { Call, Outcome } from "./agentModel.ts";

export interface Question {
  question: string;
  options: { label: string; description?: string }[];
  multiple?: boolean;
  /** Whether the answer is not to be shown. */
  secret?: boolean;
}

const TOOL = "ask_user";

/** Whether a call asks the user something, instead of asking for leave. */
export const asksUser = (name: string): boolean => name === TOOL;

/** The questions of a call that asks. */
export function questionsOf(call: Call): Question[] {
  const given = (call.input as { questions?: unknown } | null)?.questions;
  if (!Array.isArray(given)) return [];
  return (given as Partial<Question>[]).map((one) => ({ ...one, question: String(one.question ?? ""), options: Array.isArray(one.options) ? one.options : [] }));
}

/** What the user answered, by question, none for a skipped one; null when it was not answered. */
export function answersOf(outcome: Outcome | undefined): { question: string; answers: string[] }[] | null {
  if (!outcome || outcome.isError) return null;
  try {
    const told: unknown = JSON.parse(outcome.content);
    return Array.isArray(told) ? (told as { question: string; answers?: string[] }[]).map(({ question, answers }) => ({ question, answers: answers ?? [] })) : null;
  } catch {
    return null;
  }
}
