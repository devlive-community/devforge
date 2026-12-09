// A run configuration's form, from its type's schema; kept pure so it can be tested.

import type { Schema } from "../settings/schema.ts";

export interface Field {
  key: string;
  schema: Schema;
  required: boolean;
}

/** The fields of an object schema, by `x-order` and then by key. */
export function fieldsOf(schema: Schema): Field[] {
  const properties = (schema.properties ?? {}) as Record<string, Schema>;
  const required = Array.isArray(schema.required) ? (schema.required as string[]) : [];
  const order = (s: Schema) => (typeof s["x-order"] === "number" ? s["x-order"] : Number.MAX_SAFE_INTEGER);
  return Object.entries(properties)
    .map(([key, field]) => ({ key, schema: field, required: required.includes(key) }))
    .sort((a, b) => order(a.schema) - order(b.schema) || a.key.localeCompare(b.key));
}

/** The options a new configuration of a type starts with: each field's default. */
export function defaultsOf(schema: Schema): Record<string, unknown> {
  const options: Record<string, unknown> = {};
  for (const field of fieldsOf(schema)) {
    if (field.schema.default !== undefined) options[field.key] = structuredClone(field.schema.default);
  }
  return options;
}

/** `base`, or `base (2)`, `base (3)`… whichever no name in `taken` has. */
export function uniqueName(base: string, taken: readonly string[]): string {
  if (!taken.includes(base)) return base;
  for (let n = 2; ; n++) {
    const name = `${base} (${n})`;
    if (!taken.includes(name)) return name;
  }
}
