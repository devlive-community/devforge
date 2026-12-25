import assert from "node:assert/strict";
import { test } from "node:test";

import { orderTotal } from "../src/order.js";
import { problems } from "../src/validate.js";

const order = (discount) => ({ customer: "Ada", lines: [{ product: "pen", count: 1, price: 125 }], discount });

test("the discount is taken off the total, in whole cents", () => {
  assert.equal(orderTotal(order(10)), 113);
  assert.equal(orderTotal(order(100)), 0);
  assert.equal(orderTotal(order(0)), 125);
  assert.equal(orderTotal(order(undefined)), 125);
});

test("a discount is a number from 0 to 100", () => {
  for (const good of [undefined, 0, 12.5, 100]) assert.deepEqual(problems(order(good)), [], String(good));
  for (const bad of [-1, 101, "10", Number.NaN]) assert.equal(problems(order(bad)).length, 1, String(bad));
});
