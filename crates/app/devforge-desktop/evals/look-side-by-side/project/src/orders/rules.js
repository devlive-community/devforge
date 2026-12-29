import { MAX_LINES } from "./limits.js";

/** Why `input` is refused, or null. */
export function checked(input) {
  if (!input.owner) return "an owner is needed";
  if ((input.lines ?? 0) > MAX_LINES) return `at most ${MAX_LINES} lines`;
  return null;
}
