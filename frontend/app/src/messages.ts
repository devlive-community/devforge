// Message files as the core sends them (flat `a.b` keys) and as i18next stores them (nested).

export type MessageTree = { [key: string]: string | MessageTree };

/** `{"a.b": "x"}` → `{a: {b: "x"}}`. A key that is also a prefix of another keeps the text. */
export function unflatten(messages: Record<string, string>): MessageTree {
  const tree: MessageTree = {};
  for (const [key, text] of Object.entries(messages)) {
    const parts = key.split(".");
    const last = parts.pop();
    if (last === undefined) continue;
    let node = tree;
    let blocked = false;
    for (const part of parts) {
      const next = node[part];
      if (typeof next === "string") {
        blocked = true;
        break;
      }
      if (next) {
        node = next;
      } else {
        const created: MessageTree = {};
        node[part] = created;
        node = created;
      }
    }
    if (!blocked && typeof node[last] !== "object") node[last] = text;
  }
  return tree;
}
