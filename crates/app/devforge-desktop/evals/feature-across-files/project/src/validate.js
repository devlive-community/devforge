/** What is wrong with `order`, a line each; empty when nothing is. */
export function problems(order) {
  const found = [];
  if (!order.customer) found.push("customer is missing");
  if (!Array.isArray(order.lines) || order.lines.length === 0) found.push("there are no lines");
  for (const line of order.lines ?? []) {
    if (!(line.count > 0)) found.push(`${line.product}: count must be above 0`);
    if (!(line.price >= 0)) found.push(`${line.product}: price must not be below 0`);
  }
  return found;
}
