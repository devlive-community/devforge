import { TRIES } from "./limits.js";

/** Why `input` is refused, or null. */
export function checked(input) {
  if (!input.owner) return "an owner is needed";
  if ((input.tries ?? 0) > TRIES) return `at most ${TRIES} tries`;
  return null;
}
