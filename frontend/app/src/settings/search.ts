// Finding settings by the words the dialog shows for them.

import { speakerOf, type Schema } from "./schema.ts";

export interface Searchable {
  key: string;
  schema: Schema;
}

export interface SearchablePage<P extends Searchable> {
  id: string;
  plugin: string;
  title: string;
  properties: P[];
}

/**
 * The pages and settings that hold every word of `query`, ignoring case: in a setting's name,
 * description, key or choices, or the page's name, which finds all it holds. `text` puts a
 * plugin's message in words.
 */
export function searchSettings<P extends Searchable, T extends SearchablePage<P>>(
  pages: T[],
  query: string,
  text: (plugin: string, message: string) => string,
): T[] {
  const words = query.toLowerCase().split(/\s+/).filter(Boolean);
  if (words.length === 0) return [];
  const found: T[] = [];
  for (const page of pages) {
    const title = text(page.plugin, page.title);
    const properties = page.properties.filter(({ key, schema }) => {
      const messages = [schema.title, schema.description, ...(Array.isArray(schema["x-enumTitles"]) ? (schema["x-enumTitles"] as unknown[]) : [])];
      const shown = messages.flatMap((message) => (typeof message === "string" ? [text(speakerOf(page.plugin, schema), message)] : []));
      const all = [title, key, ...shown].join("\n").toLowerCase();
      return words.every((word) => all.includes(word));
    });
    if (properties.length > 0) found.push({ ...page, properties });
  }
  return found;
}
