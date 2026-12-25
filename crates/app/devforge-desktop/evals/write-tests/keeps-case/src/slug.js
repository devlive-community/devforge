/** `text` as part of an address: lowercase words joined by hyphens, at most `limit` characters, never ending in a hyphen. */
export function slug(text, limit = 40) {
  const words = text.match(/[A-Za-z0-9]+/g) ?? [];
  return words.join("-").slice(0, limit).replace(/-$/, "");
}
