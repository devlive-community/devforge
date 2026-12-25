import { roundCents } from "./money.js";

/** The total of `order` in cents. */
export function orderTotal(order) {
  return roundCents(order.lines.reduce((sum, line) => sum + line.count * line.price, 0));
}
