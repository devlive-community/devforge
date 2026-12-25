import type { DfpError } from "@devforge/protocol";

import { errorMessage } from "../errors.ts";

/**
 * Why a plugin does not work. The error names plugins by id; they are called what `plugins`
 * lists them as.
 */
export function problemText(problem: DfpError, plugins: { id: string; label: string }[]): string {
  const names = new Map(plugins.map(({ id, label }) => [id, label]));
  const call = (value: unknown): unknown => {
    if (Array.isArray(value)) return value.map(call).join(", ");
    return typeof value === "string" ? (names.get(value) ?? value) : value;
  };
  const named = ({ code, params = {}, cause }: DfpError): DfpError => ({
    code,
    params: Object.fromEntries(Object.entries(params).map(([name, value]) => [name, call(value)])),
    ...(cause && { cause: named(cause) }),
  });
  return errorMessage(named(problem));
}
