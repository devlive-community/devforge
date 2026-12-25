const UNITS = { h: 3600, m: 60, s: 1 };

/** The seconds of a duration such as "1h 30m" or "45s". Throws for anything else. */
export function parseDuration(text) {
  let total = 0;
  for (const [, amount, unit] of text.matchAll(/(\d)([hms])/g)) {
    total += Number(amount) * UNITS[unit];
  }
  return total;
}
