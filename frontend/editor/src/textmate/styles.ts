// TextMate scopes mapped to the editor's highlight styles (`cm-df-hl-<style>`), so grammar
// highlighting and the core's semantic highlighting share one set of colors.

/** Scope prefixes and their style; the first that matches the innermost scope wins. */
const RULES: [prefix: string, style: string | null][] = [
  ["comment", "comment"],
  ["punctuation.definition.comment", "comment"],
  // Code inside a string (`"${a}"`, `"$a"`): marked out, and plain itself.
  ["punctuation.section.embedded", "keyword"],
  ["punctuation.definition.template-expression", "keyword"],
  ["meta.embedded", null],
  ["constant.character.escape", "string"],
  ["string.regexp", "regexp"],
  ["string", "string"],
  ["constant.numeric", "number"],
  ["constant.language", "constant"],
  ["constant.other", "constant"],
  ["constant", "constant"],
  ["storage.type.annotation", "annotation"],
  ["punctuation.definition.annotation", "annotation"],
  ["meta.annotation", "annotation"],
  ["meta.decorator", "annotation"],
  ["keyword.operator", null],
  ["keyword", "keyword"],
  ["storage.modifier", "modifier"],
  ["storage.type", "keyword"],
  ["storage", "keyword"],
  ["entity.name.tag", "keyword"],
  ["entity.name.type", "type"],
  ["entity.name.class", "type"],
  ["entity.other.inherited-class", "type"],
  ["support.type.property-name", "property"],
  ["support.type", "type"],
  ["support.class", "type"],
  ["entity.name.function", "function"],
  ["support.function", "function"],
  ["entity.other.attribute-name", "property"],
  ["variable.other.property", "property"],
  ["variable.other.object.property", "property"],
  ["variable.parameter", "parameter"],
  ["variable.language", "keyword"],
  ["markup.heading", "keyword"],
  ["markup.bold", "keyword"],
  ["markup.inline.raw", "string"],
  ["invalid.deprecated", "deprecated"],
];

function matches(scope: string, prefix: string): boolean {
  return scope === prefix || scope.startsWith(`${prefix}.`);
}

/** The highlight style of a token with `scopes` (outermost first), or `null` for plain text. */
export function styleOf(scopes: readonly string[]): string | null {
  for (let i = scopes.length - 1; i >= 0; i -= 1) {
    const scope = scopes[i] as string;
    for (const [prefix, style] of RULES) {
      if (matches(scope, prefix)) return style;
    }
  }
  return null;
}
