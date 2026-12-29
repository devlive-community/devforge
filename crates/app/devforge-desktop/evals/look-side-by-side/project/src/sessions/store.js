// Keeps each record as the map in memory.
let last = 0;
const kept = new Map();

export async function keep(record) {
  last += 1;
  kept.set(last, record);
  return last;
}
