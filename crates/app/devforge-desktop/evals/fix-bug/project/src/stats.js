import { sum } from "./sum.js";

export function average(values) {
  return sum(values) / values.length;
}
