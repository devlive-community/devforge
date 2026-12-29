import { DUE_DAYS } from "./limits.js";

/** Why `input` is refused, or null. */
export function checked(input) {
  if (!input.owner) return "an owner is needed";
  if ((input.days ?? 0) > DUE_DAYS) return `at most ${DUE_DAYS} days`;
  return null;
}
