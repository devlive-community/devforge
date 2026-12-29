// Keeps each record as an object in the bucket exports.
let last = 0;
const kept = new Map();

export async function keep(record) {
  last += 1;
  kept.set(last, record);
  return last;
}
