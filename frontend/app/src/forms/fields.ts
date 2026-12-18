// Forms drawn from a schema a plugin declares (run configurations, new projects); kept pure so
// they can be tested.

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

/** The options a new form starts with: each field's default. */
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

/** A value the plugin offers for a field. */
export interface Choice {
  value: string;
  label?: string | null | undefined;
  detail?: string | null | undefined;
  /** The heading it is listed under. */
  group?: string | null | undefined;
}

/** `choices` whose value, label or detail holds every word of `query` (ignoring case), by
 *  group in the order the groups first come. */
export function groupChoices(choices: readonly Choice[], query: string): { name: string | null; choices: Choice[] }[] {
  const words = query.toLowerCase().split(/\s+/).filter(Boolean);
  const groups: { name: string | null; choices: Choice[] }[] = [];
  for (const choice of choices) {
    const text = [choice.value, choice.label, choice.detail, choice.group].filter(Boolean).join(" ").toLowerCase();
    if (!words.every((word) => text.includes(word))) continue;
    const name = choice.group ?? null;
    let group = groups.find((g) => g.name === name);
    if (!group) {
      group = { name, choices: [] };
      groups.push(group);
    }
    group.choices.push(choice);
  }
  return groups;
}
