// Failures from the core arrive as codes with parameters; the page words them.
import { RequestFailed, type DfpError } from "@devforge/protocol";

import i18n, { pluginText } from "./i18n.ts";

/** The message for a failed request, or a generic one for an unknown failure. */
export function errorText(reason: unknown): string {
  if (reason instanceof RequestFailed) return errorMessage(reason.error);
  return i18n.t("errors.unknown", { code: String(reason) });
}

/** The message for an error the core reported. */
export function errorMessage({ code, params }: DfpError): string {
  const key = `errors.${code}`;
  if (i18n.exists(key)) return String(i18n.t(key as never, (params ?? {}) as never));
  return i18n.t("errors.unknown", { code });
}

/**
 * The message for an error a plugin reported: its own words (`error.<code>` in its messages)
 * when it has them, else the platform's.
 */
export function pluginErrorMessage(plugin: string, error: DfpError): string {
  const key = `error.${error.code}`;
  if (i18n.exists(key, { ns: plugin as never })) return pluginText(plugin, key, error.params ?? {});
  return errorMessage(error);
}
