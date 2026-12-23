// Answers that came too late: the text moved on while a question was on its way.

/** The codes that say the document changed since the question was asked. */
const OUTDATED = new Set(["language.outdated", "lsp.content-modified", "lsp.cancelled"]);

/**
 * Whether `reason` only says that the text moved on. What the editor asks by itself while the
 * user types keeps quiet about it; what the user asked for does not.
 */
export function outdated(reason: unknown): boolean {
  const code = (reason as { error?: { code?: unknown } } | null | undefined)?.error?.code;
  return typeof code === "string" && OUTDATED.has(code);
}
