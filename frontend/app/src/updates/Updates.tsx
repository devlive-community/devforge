import type { DfpError } from "@devforge/protocol";
import { Button, Select, toast } from "@devforge/ui";
import { CircleAlert, CircleCheck, Download, RefreshCw, RotateCw } from "lucide-react";
import { useEffect, useState, type ReactNode } from "react";
import { useTranslation } from "react-i18next";

import { core } from "../dfp.ts";
import { errorMessage, errorText } from "../errors.ts";
import i18n from "../i18n.ts";
import { openSettings } from "../settings/store.ts";

/** The settings page of updates. */
export const UPDATES_PAGE = "updates";

type Status =
  | { kind: "idle" | "checking" | "upToDate" | "available" | "downloading" | "ready" }
  | { kind: "failed"; error: DfpError };

interface Release {
  version: string;
  channel: string;
  length: number;
  notes: Record<string, string>;
}

export interface UpdateView {
  current: string;
  configured: boolean;
  supported: boolean;
  status: Status;
  release: Release | null;
  checkedMs: number | null;
}

async function call<T>(method: string, params: unknown = null): Promise<T> {
  const client = await core();
  if (!client) throw new Error("no core");
  return client.request<T>(method, params);
}

function notesOf(release: Release): string | null {
  return release.notes[i18n.language] ?? release.notes.en ?? null;
}

function useUpdate(): [UpdateView | null, (view: UpdateView) => void] {
  const [view, setView] = useState<UpdateView | null>(null);
  useEffect(() => {
    let stop: (() => void) | undefined;
    void call<UpdateView>("update/state").then(setView, () => {});
    void core()?.then((client) => {
      stop = client.subscribe("update/changed", (next) => setView(next as UpdateView));
    });
    return () => stop?.();
  }, []);
  return [view, setView];
}

async function run(method: string, set: (view: UpdateView) => void) {
  try {
    set(await call<UpdateView>(method));
  } catch (reason) {
    toast({ title: errorText(reason), tone: "danger" });
  }
}

/**
 * The update channel, and beside it what the updater is doing: check, download and restart
 * into an update. A settings control (`x-control: updateChannel`).
 */
export function UpdateChannel({
  value,
  options,
  disabled,
  onChange,
}: {
  value: unknown;
  options: { value: string; label: string }[];
  disabled: boolean;
  onChange: (value: string) => void;
}) {
  const { t } = useTranslation();
  const [view, setView] = useUpdate();
  const status = view?.status.kind ?? "idle";
  const release = view?.release ?? null;
  const notes = release ? notesOf(release) : null;

  let line: ReactNode = null;
  let action: ReactNode = null;
  if (view && !view.configured) {
    line = t("update.notConfigured");
  } else if (view) {
    switch (view.status.kind) {
      case "checking":
        line = t("update.checking");
        break;
      case "upToDate":
        line = (
          <span className="inline-flex items-center gap-1 text-success">
            <CircleCheck size={13} /> {t("update.upToDate")}
          </span>
        );
        break;
      case "available":
        line = release && t("update.available", { version: release.version });
        if (release && !view.supported) line = t("update.unsupported", { version: release.version });
        else
          action = (
            <Button size="sm" variant="primary" onClick={() => void run("update/download", setView)}>
              <Download size={13} /> {t("update.download")}
            </Button>
          );
        break;
      case "downloading":
        line = t("update.downloading");
        break;
      case "ready":
        line = release && t("update.ready", { version: release.version });
        action = (
          <Button size="sm" variant="primary" onClick={() => void call("update/restart").catch((reason) => toast({ title: errorText(reason), tone: "danger" }))}>
            <RotateCw size={13} /> {t("update.restart")}
          </Button>
        );
        break;
      case "failed":
        line = (
          <span className="inline-flex items-center gap-1 text-danger">
            <CircleAlert size={13} /> {t("update.failed", { reason: errorMessage(view.status.error) })}
          </span>
        );
        break;
      default:
        break;
    }
  }

  return (
    <div className="flex w-72 flex-col items-end gap-1.5">
      <div className="flex items-center gap-2">
        <Select
          value={typeof value === "string" ? value : null}
          disabled={disabled}
          onValueChange={(next: string) => onChange(next)}
          options={options}
          className="w-32"
        />
        <Button
          size="sm"
          disabled={!view?.configured || status === "checking" || status === "downloading"}
          loading={status === "checking"}
          onClick={() => void run("update/check", setView)}
        >
          <RefreshCw size={13} /> {t("update.check")}
        </Button>
      </div>
      <div className="text-right text-xs text-fg-muted">
        <div>{view && t("update.current", { version: view.current })}</div>
        {line && <div>{line}</div>}
        {view?.checkedMs && status !== "checking" && (
          <div className="text-fg-subtle">{t("update.checkedAt", { time: new Date(view.checkedMs).toLocaleString(i18n.language) })}</div>
        )}
      </div>
      {notes && (status === "available" || status === "ready") && (
        <div className="max-h-32 w-full overflow-auto whitespace-pre-wrap rounded-control bg-surface-2 p-2 text-xs text-fg-muted">
          <div className="pb-1 font-medium text-fg">{t("update.notes")}</div>
          {notes}
        </div>
      )}
      {action}
    </div>
  );
}

/**
 * Shows the updates page when the core asks (Check for Updates…), and tells the user in the
 * focused window when an update is on offer or ready.
 */
export async function connectUpdates(): Promise<void> {
  const client = await core();
  if (!client) return;
  client.subscribe("update/open", (params) => {
    openSettings(UPDATES_PAGE);
    if ((params as { check?: boolean } | null)?.check) void call("update/check").catch(() => {});
  });
  let told = "";
  client.subscribe("update/changed", (next) => {
    const view = next as UpdateView;
    const release = view.release;
    if (!release || !document.hasFocus()) return;
    const kind = view.status.kind;
    const key = `${kind}:${release.version}`;
    if (key === told) return;
    if (kind === "available" && view.supported) {
      told = key;
      toast({
        title: i18n.t("update.availableToast", { version: release.version }),
        duration: 0,
        action: { label: i18n.t("update.download"), onClick: () => void call("update/download").catch((reason) => toast({ title: errorText(reason), tone: "danger" })) },
      });
    } else if (kind === "ready") {
      told = key;
      toast({
        title: i18n.t("update.readyToast", { version: release.version }),
        duration: 0,
        tone: "success",
        action: { label: i18n.t("update.restart"), onClick: () => void call("update/restart").catch((reason) => toast({ title: errorText(reason), tone: "danger" })) },
      });
    }
  });
}
