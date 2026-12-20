import { toast } from "@devforge/ui";
import i18next from "i18next";

import { core } from "../dfp.ts";
import { errorText } from "../errors.ts";

/** What `settings/import` answers. */
export interface Imported {
  path: string;
  settings: number;
  bindings: number;
  refused: string[];
}

async function call<T>(method: string): Promise<T> {
  const client = await core();
  if (!client) throw new Error("no core");
  return client.request<T>(method, null);
}

/** Asks for an export file and takes its settings and keymap; `null` if the user cancels. */
export async function importSettings(): Promise<Imported | null> {
  try {
    const imported = await call<Imported | null>("settings/import");
    if (!imported) return null;
    toast({ title: i18next.t("settings.transfer.imported", { settings: imported.settings, bindings: imported.bindings }), tone: "success" });
    if (imported.refused.length > 0) {
      toast({ title: i18next.t("settings.transfer.refused", { count: imported.refused.length, keys: imported.refused.join(", ") }), tone: "warning" });
    }
    return imported;
  } catch (reason) {
    toast({ title: errorText(reason), tone: "danger" });
    return null;
  }
}

/** Asks where to save, and writes the user's settings and keymap there. */
export async function exportSettings(): Promise<void> {
  try {
    const saved = await call<{ path: string } | null>("settings/export");
    if (saved) toast({ title: i18next.t("settings.transfer.exported", { path: saved.path }), tone: "success" });
  } catch (reason) {
    toast({ title: errorText(reason), tone: "danger" });
  }
}

/** Runs Import Settings… and Export Settings… of the File menu in this window. */
export async function connectSettingsTransfer(): Promise<void> {
  const client = await core();
  if (!client) return;
  client.subscribe("settings/transfer", (params) => {
    if ((params as { export?: boolean } | null)?.export) void exportSettings();
    else void importSettings();
  });
}
