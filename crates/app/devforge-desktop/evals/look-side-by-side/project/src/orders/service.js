import { checked } from "./rules.js";
import { keep } from "./store.js";

/** Checks what came in, then keeps it. */
export async function create(input) {
  const problem = checked(input);
  if (problem) return { error: problem };
  const record = { ...input, at: Date.now() };
  return { id: await keep(record), ...record };
}
