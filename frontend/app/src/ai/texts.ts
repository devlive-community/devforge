// Text files from outside the IDE that go along with a task. The page is not told where they are,
// so their text is sent, not a path.

export interface AttachedText {
  name: string;
  text: string;
}

/** The most files of one message, and the bytes of one. */
export const MOST_TEXTS = 8;
export const MOST_BYTES = 256 * 1024;

/** `file` as text; null when it is too large or none. */
export async function textOf(file: Blob & { name: string }): Promise<AttachedText | null> {
  if (file.size > MOST_BYTES) return null;
  try {
    const text = new TextDecoder("utf-8", { fatal: true }).decode(await file.arrayBuffer());
    return text.includes("\0") ? null : { name: file.name, text };
  } catch {
    return null;
  }
}

/** The pieces of context they are. */
export const itemsOf = (texts: readonly AttachedText[]): Record<string, unknown>[] =>
  texts.map(({ name, text }) => ({ kind: "attachment", title: name, text, priority: "mentioned" }));
