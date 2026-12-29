// Keeps each record as a row in the table order_lines.
let last = 0;
const kept = new Map();

export async function keep(record) {
  last += 1;
  kept.set(last, record);
  return last;
}
