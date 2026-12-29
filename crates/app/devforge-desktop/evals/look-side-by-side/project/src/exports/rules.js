import { KEEP_HOURS } from "./limits.js";

/** Why `input` is refused, or null. */
export function checked(input) {
  if (!input.owner) return "an owner is needed";
  if ((input.hours ?? 0) > KEEP_HOURS) return `at most ${KEEP_HOURS} hours`;
  return null;
}
