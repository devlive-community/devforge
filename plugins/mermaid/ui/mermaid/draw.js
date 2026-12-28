// Draws Mermaid text with the library's own renderer, which needs no page.

import "../vendor/mermaid.min.js";

const { mermaid } = globalThis;

/** The most characters a diagram may have: larger ones would hold the window up. */
const MOST = 100_000;

/**
 * Why `error` came, in the words of `t`. The library's message says where, and what it expected.
 * @param {any} error
 * @param {(key: string, values?: Record<string, unknown>) => string} t
 */
function reason(error, t) {
  if (error?.code === "UNSUPPORTED_DIAGRAM") return t("mermaid.unknown");
  const said = String(error?.shortMessage || error?.message || error);
  return error?.line ? t("mermaid.wrongAt", { line: error.line, reason: said }) : t("mermaid.wrong", { reason: said });
}

/**
 * @param {string} text
 * @param {boolean} dark
 * @param {(key: string, values?: Record<string, unknown>) => string} t
 */
export async function draw(text, dark, t) {
  if (text.length > MOST) throw new Error(t("mermaid.large", { count: MOST }));
  let drawn;
  try {
    // Strict: what the text names is shown, never followed or run.
    drawn = await mermaid.render("diagram", text, { config: { securityLevel: "strict", maxTextSize: MOST, theme: dark ? "dark" : "default" } });
  } catch (error) {
    throw new Error(reason(error, t));
  }
  const { width, height } = drawn;
  // As a picture it needs a size of its own, not that of what holds it.
  const svg = drawn.svg.replace(/^<svg([^>]*?) width="100%"/, `<svg$1 width="${width}" height="${height}"`);
  return { svg, width, height };
}
