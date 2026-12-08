import { Badge, Button, Checkbox, ConfirmDialog, IconButton, Input, Modal, ScrollArea, Spinner, Switch, toast } from "@devforge/ui";
import { History, PackagePlus, Search, ShieldAlert, Trash2 } from "lucide-react";
import { useCallback, useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { create } from "zustand";

import { core } from "../dfp.ts";
import { errorText } from "../errors.ts";
import i18n, { loadNamespaces, pluginText } from "../i18n.ts";

interface PluginSummary {
  id: string;
  name: string;
  version: string;
  state: "installed" | "resolved" | "resolveFailed" | "active" | "unloaded" | "disabled" | "pendingRestart" | "quarantined";
  origin: "bundled" | "user";
  problem: string | null;
  removable: boolean;
  rollback: string | null;
}

interface ChangeReport {
  applied: boolean;
  restartRequired: boolean;
  cascade: string[];
  problems: string[];
}

interface PackageInfo {
  token: string;
  id: string;
  name: string;
  version: string;
  installed: string | null;
  permissions: string[];
  addedPermissions: string[];
  trust: "unsigned" | "selfSigned" | "trustedAuthor" | "marketplace";
  pack: PackReview | null;
}

type MemberState = "installed" | "available" | "incompatible" | "missing";

interface PackMember {
  id: string;
  name: string;
  label: string | null;
  version: string | null;
  requires: string;
  optional: boolean;
  state: MemberState;
  size: number;
  permissions: string[];
}

interface PackReview {
  members: PackMember[];
  size: number;
  permissions: string[];
  missing: string[];
}

/** A size in bytes, in the interface language. */
export function sizeText(bytes: number): string {
  const units = ["byte", "kilobyte", "megabyte", "gigabyte"] as const;
  let value = bytes;
  let unit = 0;
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit += 1;
  }
  return new Intl.NumberFormat(i18n.language, { style: "unit", unit: units[unit], unitDisplay: "short", maximumFractionDigits: 1 }).format(value);
}

const MEMBER_TONES = { installed: "neutral", available: "primary", incompatible: "danger", missing: "danger" } as const;

/** The members of a pack: what comes with it, and the optional ones to leave out. */
function PackMembers({ pack, skip, onSkip }: { pack: PackReview; skip: Set<string>; onSkip: (id: string, left: boolean) => void }) {
  const { t } = useTranslation();
  const chosen = pack.members.filter((m) => m.state === "available" && !skip.has(m.id));
  const size = chosen.reduce((sum, m) => sum + m.size, 0);
  const permissions = [...new Set([...pack.permissions.filter((p) => !pack.members.some((m) => m.permissions.includes(p))), ...chosen.flatMap((m) => m.permissions)])].sort();
  return (
    <>
      <div>
        <div className="mb-1 flex items-center justify-between text-xs font-medium text-fg-muted">
          <span>{t("plugins.pack.members", { count: pack.members.length })}</span>
          <span>{t("plugins.pack.size", { size: sizeText(size) })}</span>
        </div>
        <ul className="flex flex-col divide-y divide-border rounded-control border border-border">
          {pack.members.map((member) => {
            const name = member.label ?? pluginText(member.id, member.name);
            const choosable = member.optional && member.state === "available";
            const left = choosable && skip.has(member.id);
            return (
              <li key={member.id} className="flex items-center gap-2 px-2 py-1.5 text-xs">
                {choosable ? (
                  <Checkbox checked={!skip.has(member.id)} onCheckedChange={(on) => onSkip(member.id, !on)} label={name} className="flex-1" />
                ) : (
                  <span className="flex-1 text-[13px] text-fg">{name}</span>
                )}
                {member.optional && <Badge tone="neutral">{t("plugins.pack.optional")}</Badge>}
                <span className="w-16 text-right font-mono text-fg-muted">{member.version ?? member.requires}</span>
                <span className="w-16 text-right text-fg-muted">{member.state === "available" ? sizeText(member.size) : ""}</span>
                <Badge tone={left ? "neutral" : MEMBER_TONES[member.state]} className="w-24 justify-center">
                  {t(left ? "plugins.pack.state.left" : `plugins.pack.state.${member.state}`)}
                </Badge>
              </li>
            );
          })}
        </ul>
      </div>
      {pack.missing.length > 0 && (
        <div className="flex items-start gap-2 rounded-control bg-danger-soft p-2 text-xs text-danger">
          <ShieldAlert size={14} className="mt-0.5 shrink-0" />
          {t("plugins.pack.missing", { plugins: pack.missing.join(", ") })}
        </div>
      )}
      <Permissions permissions={permissions} />
    </>
  );
}

function Permissions({ permissions, added }: { permissions: string[]; added?: string[] | undefined }) {
  const { t } = useTranslation();
  return (
    <div>
      <div className="mb-1 text-xs font-medium text-fg-muted">{t("plugins.permissions")}</div>
      {permissions.length === 0 ? (
        <p className="text-xs text-fg-muted">{t("plugins.noPermissions")}</p>
      ) : (
        <ul className="flex flex-col gap-0.5 font-mono text-xs text-fg">
          {permissions.map((permission) => (
            <li key={permission} className="flex items-center gap-2">
              {permission}
              {added?.includes(permission) && <Badge tone="warning">{t("plugins.newPermission")}</Badge>}
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}

/** Whether the plugin manager is open. */
export const usePluginsDialog = create<{ open: boolean }>()(() => ({ open: false }));

/** Opens the plugin manager when the core asks (the Plugins menu entry). */
export async function connectPluginsDialog(): Promise<void> {
  const client = await core();
  client?.subscribe("plugins/open", () => usePluginsDialog.setState({ open: true }));
}

async function call<T>(method: string, params: unknown): Promise<T> {
  const client = await core();
  if (!client) throw new Error("no core");
  return client.request<T>(method, params);
}

/** A problem code in words: the host's message if it has one, else the code. */
function problemText(code: string): string {
  const key = `errors.${code}`;
  return i18n.exists(key) ? String(i18n.t(key as never)) : code;
}

/** Tells the user what a change did when it did not simply apply. */
function report(result: ChangeReport) {
  if (result.restartRequired) toast({ title: i18n.t("plugins.restartRequired"), tone: "warning" });
  else if (result.problems.length > 0) toast({ title: result.problems.map(problemText).join("; "), tone: "warning" });
}

function StateBadge({ plugin }: { plugin: PluginSummary }) {
  const { t } = useTranslation();
  switch (plugin.state) {
    case "disabled":
      return <Badge tone="neutral">{t("plugins.state.disabled")}</Badge>;
    case "resolveFailed":
      return <Badge tone="danger">{t("plugins.state.failed")}</Badge>;
    case "quarantined":
      return <Badge tone="danger">{t("plugins.state.quarantined")}</Badge>;
    case "pendingRestart":
      return <Badge tone="warning">{t("plugins.state.pendingRestart")}</Badge>;
    default:
      return null;
  }
}

function PackageReview({ info, busy, onInstall, onCancel }: { info: PackageInfo; busy: boolean; onInstall: (skip: string[]) => void; onCancel: () => void }) {
  const { t } = useTranslation();
  const [skip, setSkip] = useState<Set<string>>(new Set());
  const trusted = info.trust === "trustedAuthor" || info.trust === "marketplace";
  const blocked = (info.pack?.missing.length ?? 0) > 0;
  return (
    <div className="flex flex-col gap-3 py-2">
      <div>
        <div className="flex items-center gap-2 text-sm font-semibold text-fg">
          {pluginText(info.id, info.name)}
          {info.pack && <Badge tone="primary">{t("plugins.pack.badge")}</Badge>}
        </div>
        <div className="font-mono text-xs text-fg-muted">
          {info.id} · {info.installed ? t("plugins.updateFrom", { from: info.installed, to: info.version }) : info.version}
        </div>
      </div>
      {!trusted && (
        <div className="flex items-start gap-2 rounded-control bg-warning-soft p-2 text-xs text-warning">
          <ShieldAlert size={14} className="mt-0.5 shrink-0" />
          {t(info.trust === "selfSigned" ? "plugins.trust.selfSigned" : "plugins.trust.unsigned")}
        </div>
      )}
      {info.pack ? (
        <PackMembers
          pack={info.pack}
          skip={skip}
          onSkip={(id, left) =>
            setSkip((current) => {
              const next = new Set(current);
              if (left) next.add(id);
              else next.delete(id);
              return next;
            })
          }
        />
      ) : (
        <Permissions permissions={info.permissions} added={info.installed ? info.addedPermissions : undefined} />
      )}
      <div className="flex justify-end gap-2">
        <Button variant="ghost" onClick={onCancel} disabled={busy}>
          {t("common.cancel")}
        </Button>
        <Button variant="primary" onClick={() => onInstall([...skip])} loading={busy} disabled={blocked}>
          {info.installed ? t("plugins.update") : t("plugins.install")}
        </Button>
      </div>
    </div>
  );
}

/** The plugin manager: what is installed, and installing, updating, switching off and removing. */
export function PluginsDialog() {
  const { t } = useTranslation();
  const open = usePluginsDialog((state) => state.open);
  const [query, setQuery] = useState("");
  const [plugins, setPlugins] = useState<PluginSummary[] | null>(null);
  const [review, setReview] = useState<PackageInfo | null>(null);
  const [busy, setBusy] = useState(false);
  const [confirm, setConfirm] = useState<{ title: string; message: string; label: string; danger: boolean; run: () => Promise<void> } | null>(null);

  const load = useCallback(async () => {
    try {
      const found = await call<PluginSummary[]>("plugins/list", { query });
      const client = await core();
      if (client) await loadNamespaces(client, found.map((p) => p.id));
      setPlugins(found);
    } catch (reason) {
      toast({ title: errorText(reason), tone: "danger" });
    }
  }, [query]);

  useEffect(() => {
    if (open) void load();
  }, [open, load]);

  useEffect(() => {
    if (!open) return;
    let stop: (() => void) | undefined;
    void core()?.then((client) => {
      stop = client.subscribe("plugins/changed", () => void load());
    });
    return () => stop?.();
  }, [open, load]);

  const change = async (method: string, params: unknown) => {
    setBusy(true);
    try {
      report(await call<ChangeReport>(method, params));
    } catch (reason) {
      toast({ title: errorText(reason), tone: "danger" });
    } finally {
      setBusy(false);
      void load();
    }
  };

  const toggle = async (plugin: PluginSummary, enabled: boolean) => {
    if (enabled) return change("plugins/setEnabled", { id: plugin.id, enabled });
    try {
      const impact = await call<{ requiredBy: string[] }>("plugins/disableImpact", { id: plugin.id });
      if (impact.requiredBy.length === 0) return change("plugins/setEnabled", { id: plugin.id, enabled });
      setConfirm({
        title: t("plugins.disableTitle", { name: pluginText(plugin.id, plugin.name) }),
        message: t("plugins.disableCascade", { plugins: impact.requiredBy.join(", ") }),
        label: t("plugins.disable"),
        danger: false,
        run: () => change("plugins/setEnabled", { id: plugin.id, enabled }),
      });
    } catch (reason) {
      toast({ title: errorText(reason), tone: "danger" });
    }
  };

  const pick = async () => {
    setBusy(true);
    try {
      const { package: found } = await call<{ package: PackageInfo | null }>("plugins/pickPackage", null);
      if (found) {
        const client = await core();
        if (client) await loadNamespaces(client, [found.id, ...(found.pack?.members.filter((m) => m.state === "installed").map((m) => m.id) ?? [])]);
        setReview(found);
      }
    } catch (reason) {
      toast({ title: errorText(reason), tone: "danger" });
    } finally {
      setBusy(false);
    }
  };

  const close = () => {
    if (review) void call("plugins/discard", { token: review.token }).catch(() => {});
    setReview(null);
    usePluginsDialog.setState({ open: false });
  };

  return (
    <>
      <Modal open={open} onOpenChange={(next) => !next && close()} title={t("plugins.title")} closeLabel={t("common.close")} size="lg" busy={busy}>
        {review ? (
          <PackageReview
            info={review}
            busy={busy}
            onCancel={() => {
              void call("plugins/discard", { token: review.token }).catch(() => {});
              setReview(null);
            }}
            onInstall={async (skip) => {
              await change("plugins/install", { token: review.token, skip });
              setReview(null);
            }}
          />
        ) : (
          <div className="flex h-[440px] flex-col">
            <div className="flex items-center gap-2 pb-2">
              <Input
                type="search"
                aria-label={t("plugins.search")}
                placeholder={t("plugins.search")}
                leading={<Search size={14} />}
                value={query}
                onValueChange={setQuery}
                className="flex-1"
              />
              <Button onClick={() => void pick()} disabled={busy}>
                <PackagePlus size={14} /> {t("plugins.installFromDisk")}
              </Button>
            </div>
            <ScrollArea className="-mx-5 flex-1 border-t border-border px-5">
              {!plugins ? (
                <div className="flex h-full items-center justify-center">
                  <Spinner className="size-4" />
                </div>
              ) : plugins.length === 0 ? (
                <p className="py-6 text-center text-[13px] text-fg-muted">{t("plugins.none")}</p>
              ) : (
                <ul aria-label={t("plugins.installed")}>
                  {plugins.map((plugin) => {
                    const enabled = plugin.state !== "disabled" && plugin.state !== "quarantined";
                    const name = pluginText(plugin.id, plugin.name);
                    return (
                      <li key={plugin.id} className="flex items-center gap-3 border-b border-border py-2.5 last:border-b-0">
                        <div className="min-w-0 flex-1">
                          <div className="flex items-center gap-2 text-[13px] text-fg">
                            <span className="truncate font-medium">{name}</span>
                            <span className="text-xs text-fg-muted">{plugin.version}</span>
                            {plugin.origin === "bundled" && <Badge tone="neutral">{t("plugins.bundled")}</Badge>}
                            <StateBadge plugin={plugin} />
                          </div>
                          <div className="truncate font-mono text-[11px] text-fg-subtle">{plugin.id}</div>
                          {plugin.problem && <div className="text-xs text-danger">{problemText(plugin.problem)}</div>}
                        </div>
                        {plugin.rollback && (
                          <IconButton
                            size="sm"
                            label={t("plugins.rollbackTo", { version: plugin.rollback })}
                            icon={<History size={14} />}
                            disabled={busy}
                            onClick={() => void change("plugins/rollback", { id: plugin.id })}
                          />
                        )}
                        {plugin.removable && (
                          <IconButton
                            size="sm"
                            label={t("plugins.uninstall")}
                            icon={<Trash2 size={14} />}
                            disabled={busy}
                            onClick={() =>
                              setConfirm({
                                title: t("plugins.uninstallTitle", { name }),
                                message: t("plugins.uninstallHint"),
                                label: t("plugins.uninstall"),
                                danger: true,
                                run: () => change("plugins/uninstall", { id: plugin.id }),
                              })
                            }
                          />
                        )}
                        <Switch
                          checked={enabled}
                          disabled={busy || plugin.state === "quarantined"}
                          label={<span className="sr-only">{name}</span>}
                          onCheckedChange={(checked) => void toggle(plugin, checked)}
                        />
                      </li>
                    );
                  })}
                </ul>
              )}
            </ScrollArea>
          </div>
        )}
      </Modal>
      <ConfirmDialog
        open={confirm !== null}
        onOpenChange={(next) => !next && setConfirm(null)}
        title={confirm?.title ?? ""}
        message={confirm?.message}
        confirmLabel={confirm?.label ?? ""}
        cancelLabel={t("common.cancel")}
        closeLabel={t("common.close")}
        danger={confirm?.danger}
        onConfirm={() => {
          const run = confirm?.run;
          setConfirm(null);
          void run?.();
        }}
      />
    </>
  );
}
