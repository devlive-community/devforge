// Failures from the core arrive as codes with parameters; the page words them.
import { RequestFailed, type DfpError } from "@devforge/protocol";

import i18n, { hasPluginText, pluginText } from "./i18n.ts";

/**
 * The message for a failed request, or for an error the core tells of in a notification; a generic
 * one for an unknown failure.
 */
export function errorText(reason: unknown): string {
  if (reason instanceof RequestFailed) return errorMessage(reason.error);
  if (typeof (reason as DfpError | null)?.code === "string") return errorMessage(reason as DfpError);
  return i18n.t("errors.unknown", { code: String(reason) });
}

/**
 * The message for an error the core reported: its own, or that of the plugin it came from, when
 * the error names one (`plugin`) and the plugin has words for it.
 */
export function errorMessage(error: DfpError): string {
  const reasons = unmet(error);
  return reasons.length > 0 ? reasons.map(message).join("; ") : message(error);
}

/**
 * What stands in the way of a plugin's dependencies: such an error is a chain of all there is to
 * say. That the plugin itself is wanted goes without saying.
 */
function unmet(error: DfpError): DfpError[] {
  const found: DfpError[] = [];
  for (let at: DfpError | undefined = error; at?.code.startsWith("resolver."); at = at.cause) {
    if (at.code.startsWith("resolver.explain.") && at.code !== "resolver.explain.required-by-user") found.push(at);
  }
  return found;
}

function message({ code, params }: DfpError): string {
  const key = `errors.${code}`;
  if (i18n.exists(key)) return String(i18n.t(key as never, (params ?? {}) as never));
  const plugin = params?.plugin;
  if (typeof plugin === "string" && hasPluginText(plugin, `error.${code}`)) return pluginText(plugin, `error.${code}`, params ?? {});
  return i18n.t("errors.unknown", { code });
}

/**
 * The message for an error a plugin reported: its own words (`error.<code>` in its messages)
 * when it has them, else the platform's.
 */
export function pluginErrorMessage(plugin: string, error: DfpError): string {
  const key = `error.${error.code}`;
  if (hasPluginText(plugin, key)) return pluginText(plugin, key, error.params ?? {});
  return errorMessage(error);
}
