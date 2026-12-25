import { readFileSync } from "node:fs";

import { formatCents } from "./money.js";
import { orderTotal } from "./order.js";
import { problems } from "./validate.js";

for (const order of JSON.parse(readFileSync(process.argv[2], "utf8"))) {
  const found = problems(order);
  console.log(found.length ? `invalid: ${found.join(", ")}` : `${order.customer}: ${formatCents(orderTotal(order))}`);
}
