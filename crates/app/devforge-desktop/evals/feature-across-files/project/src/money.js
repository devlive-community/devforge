/** Whole cents, halves away from zero. */
export function roundCents(amount) {
  return Math.sign(amount) * Math.round(Math.abs(amount));
}

export function formatCents(cents) {
  return `$${(cents / 100).toFixed(2)}`;
}
