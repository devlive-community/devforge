import assert from "node:assert/strict";
import { test } from "node:test";

import { orderTotal } from "../src/order.js";
import { problems } from "../src/validate.js";

const lines = [{ product: "pen", count: 3, price: 125 }];

test("adds up the lines", () => {
  assert.equal(orderTotal({ customer: "Ada", lines }), 375);
});

test("an order needs a customer and lines", () => {
  assert.deepEqual(problems({ lines: [] }), ["customer is missing", "there are no lines"]);
});
