import type { DfpError } from "@devforge/protocol";
import { Badge, Button, Checkbox, Modal, Progress, ScrollArea, Spinner, toast } from "@devforge/ui";
import { FileInput } from "lucide-react";
import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";

import { core, follow } from "../dfp.ts";
import { errorText } from "../errors.ts";
import i18n, { loadNamespaces, pluginText } from "../i18n.ts";
import { PropertyRow, type Property } from "../settings/SettingsDialog.tsx";
import { importSettings, type Imported } from "../settings/transfer.ts";
import { holdTelemetryQuestion } from "../telemetry/Telemetry.tsx";

interface CatalogPack {
  file: string;
  id: string;
  version: string;
  label: string;
  description: string | null;
  members: number;
}

/** Something to start with from the marketplace: a pack, or a language's plugin. */
interface Stack {
  id: string;
  name: string;
  description: string | null;
  members: number;
  locked: boolean;
}

interface Offered {
  stacks: Stack[];
  problem: DfpError | null;
}

/** How long the wizard waits for the marketplace before it opens; it goes on reading after. */
const PATIENCE = 5_000;

interface PackageInfo {
  token: string;
  pack: { missing: string[] } | null;
}

/** A step a plugin (or the platform) contributed, with the settings it shows. */
interface SettingsStep {
  id: string;
  plugin: string;
  title: string;
  description: string | null;
  properties: { plugin: string; property: Property }[];
}

type Step = { kind: "stacks" } | { kind: "settings"; step: SettingsStep } | { kind: "import" };

async function call<T>(method: string, params: unknown = null): Promise<T> {
  const client = await core();
  if (!client) throw new Error("no core");
  return client.request<T>(method, params);
}

/**
 * The first-run wizard of the welcome window: the stacks to start with, the platform's and
 * plugins' steps (appearance, …) and importing settings. Shown once; everything is loaded
 * before it opens, so its first frame is complete.
 */
export function Onboarding() {
  const { t } = useTranslation();
  const [steps, setSteps] = useState<Step[] | null>(null);
  const [packs, setPacks] = useState<CatalogPack[]>([]);
  /** What the marketplace offers; `null` while it is read, "none" when there is none. */
  const [market, setMarket] = useState<Offered | "none" | null>("none");
  const [progress, setProgress] = useState<{ done: number; total: number } | null>(null);
  /** How many of the chosen stacks the last step installed. */
  const [installed, setInstalled] = useState(0);
  const [chosen, setChosen] = useState<Set<string>>(new Set());
  const [index, setIndex] = useState(0);
  const [busy, setBusy] = useState(false);
  const [imported, setImported] = useState<Imported | null>(null);

  useEffect(() => follow("marketplace/progress", (next) => setProgress(next as { done: number; total: number })), []);

  const readMarket = async () => {
    setMarket(null);
    const offered = await call<Offered>("marketplace/stacks", { locale: i18n.language }).catch((problem: unknown) => ({ stacks: [], problem: problem as DfpError }));
    setMarket(offered);
    return offered;
  };

  useEffect(() => {
    let live = true;
    void (async () => {
      try {
        const state = await call<{ wizard: boolean; offerStacks: boolean }>("onboarding/state");
        if (!state.wizard) {
          holdTelemetryQuestion(false);
          return;
        }
        const found = state.offerStacks ? (await call<{ packs: CatalogPack[] }>("plugins/catalog")).packs : [];
        const { repositories } = await call<{ repositories: unknown[] }>("marketplace/state");
        // Read before the wizard opens, unless the network takes its time.
        if (repositories.length > 0) await Promise.race([readMarket(), new Promise((done) => setTimeout(done, PATIENCE))]);
        const contributed = await call<SettingsStep[]>("onboarding/steps");
        const client = await core();
        if (client) await loadNamespaces(client, [...new Set(contributed.flatMap((s) => [s.plugin, ...s.properties.map((p) => p.plugin)]))]);
        if (!live) return;
        setPacks(found);
        setSteps([
          ...(found.length > 0 || repositories.length > 0 ? [{ kind: "stacks" } as const] : []),
          ...contributed.map((step) => ({ kind: "settings", step }) as const),
          { kind: "import" },
        ]);
      } catch {
        // The welcome window works without it.
        holdTelemetryQuestion(false);
      }
    })();
    return () => {
      live = false;
    };
  }, []);

  const finish = async () => {
    await call("onboarding/finish").catch(() => {});
    setSteps(null);
    holdTelemetryQuestion(false);
  };

  const refresh = async () => {
    const contributed = await call<SettingsStep[]>("onboarding/steps").catch(() => null);
    if (!contributed) return;
    setSteps((current) =>
      current?.map((step) => (step.kind === "settings" ? { kind: "settings", step: contributed.find((s) => s.id === step.step.id) ?? step.step } : step)) ?? null,
    );
  };

  const set = async (key: string, value: unknown) => {
    try {
      await call("settings/set", { key, value });
    } catch (reason) {
      toast({ title: errorText(reason), tone: "danger" });
    }
    await refresh();
  };

  const install = async () => {
    setInstalled(0);
    let count = 0;
    for (const pack of packs.filter((p) => chosen.has(p.id))) {
      try {
        const info = await call<PackageInfo>("plugins/inspect", { path: pack.file });
        if (info.pack && info.pack.missing.length > 0) {
          await call("plugins/discard", { token: info.token }).catch(() => {});
          toast({ title: t("onboarding.incomplete", { name: pack.label, plugins: info.pack.missing.join(", ") }), tone: "warning" });
          continue;
        }
        await call("plugins/install", { token: info.token });
        count += 1;
      } catch (reason) {
        toast({ title: errorText(reason), tone: "danger" });
      }
    }
    const ids = market && market !== "none" ? market.stacks.filter((stack) => chosen.has(stack.id)).map((stack) => stack.id) : [];
    if (ids.length > 0) {
      try {
        const done = await call<{ installed: string[]; failed: { name: string; error: DfpError }[] }>("marketplace/installAll", { ids, locale: i18n.language });
        // What came with them is not counted: these are the stacks chosen.
        count += done.installed.filter((id) => ids.includes(id)).length;
        for (const { name, error } of done.failed) toast({ title: t("onboarding.failed", { name, reason: errorText(error) }), tone: "danger" });
      } catch (reason) {
        toast({ title: errorText(reason), tone: "danger" });
      }
    }
    setProgress(null);
    setInstalled(count);
    setChosen(new Set());
  };

  if (!steps) return null;
  const step: Step = steps[index] ?? steps[0] ?? { kind: "import" };
  const last = index >= steps.length - 1;

  const next = async () => {
    setBusy(true);
    try {
      if (step.kind === "stacks" && chosen.size > 0) await install();
      if (last) await finish();
      else {
        await refresh();
        setIndex(index + 1);
      }
    } finally {
      setBusy(false);
    }
  };

  const choose = (id: string, on: boolean) =>
    setChosen((current) => {
      const next = new Set(current);
      if (on) next.add(id);
      else next.delete(id);
      return next;
    });

  const doImport = async () => {
    setBusy(true);
    try {
      const done = await importSettings();
      if (done) {
        setImported(done);
        await refresh();
      }
    } finally {
      setBusy(false);
    }
  };

  let title: string;
  let description: string | null;
  let body;
  switch (step.kind) {
    case "stacks":
      title = t("onboarding.title");
      description = t("onboarding.description");
      body = (
        <ul className="flex flex-col gap-1 py-1">
          {packs.map((pack) => (
            <li key={pack.id} className="rounded-control px-2 py-2">
              <Checkbox
                checked={chosen.has(pack.id)}
                disabled={busy}
                onCheckedChange={(on) => choose(pack.id, on)}
                label={pack.label}
                description={[pack.description, t("onboarding.members", { count: pack.members })].filter(Boolean).join(" · ")}
              />
            </li>
          ))}
          {market !== "none" &&
            market?.stacks.filter((stack) => !packs.some((pack) => pack.id === stack.id)).map((stack) => (
              <li key={stack.id} className="flex items-center gap-2 rounded-control px-2 py-2">
                <Checkbox
                  checked={chosen.has(stack.id)}
                  disabled={busy || stack.locked}
                  onCheckedChange={(on) => choose(stack.id, on)}
                  label={stack.name}
                  description={[stack.description, stack.members > 0 ? t("onboarding.members", { count: stack.members }) : null].filter(Boolean).join(" · ")}
                  className="flex-1"
                />
                {stack.locked && (
                  <span title={t("marketplace.locked")}>
                    <Badge tone="primary">{t("marketplace.edition", { edition: "Ultimate" })}</Badge>
                  </span>
                )}
              </li>
            ))}
          {market === null && (
            <li role="status" className="flex items-center gap-2 px-2 py-2 text-[13px] text-fg-muted">
              <Spinner className="size-4" />
              {t("onboarding.loadingStacks")}
            </li>
          )}
          {market !== null && market !== "none" && market.problem && market.stacks.length === 0 && (
            <li className="flex flex-col items-start gap-2 px-2 py-2 text-[13px] text-fg-muted">
              {t("onboarding.stacksUnavailable", { reason: errorText(market.problem) })}
              <Button size="sm" variant="secondary" onClick={() => void readMarket()}>
                {t("onboarding.retry")}
              </Button>
            </li>
          )}
        </ul>
      );
      break;
    case "settings":
      title = pluginText(step.step.plugin, step.step.title);
      description = step.step.description ? pluginText(step.step.plugin, step.step.description) : null;
      body = (
        <div className="flex flex-col">
          {step.step.properties.map(({ plugin, property }) => (
            <PropertyRow key={property.key} plugin={plugin} property={property} onSet={(key, value) => void set(key, value)} />
          ))}
        </div>
      );
      break;
    case "import":
      title = t("onboarding.import");
      description = t("onboarding.importHint");
      body = (
        <div className="flex flex-col items-start gap-3 py-2 text-[13px]">
          <Button variant="secondary" onClick={() => void doImport()} disabled={busy}>
            <FileInput size={14} />
            {t("onboarding.importChoose")}
          </Button>
          <p className="text-fg-muted">
            {imported
              ? t("settings.transfer.imported", { settings: imported.settings, bindings: imported.bindings })
              : t("onboarding.importNothing")}
          </p>
        </div>
      );
      break;
  }

  return (
    <Modal
      open
      onOpenChange={(open) => !open && !busy && void finish()}
      title={t("onboarding.welcome")}
      closeLabel={t("common.close")}
      size="lg"
      busy={busy}
      dismissible={false}
      footer={
        <div className="flex w-full items-center gap-2">
          <Button variant="ghost" onClick={() => void finish()} disabled={busy}>
            {t("onboarding.skip")}
          </Button>
          <span role="status" className="flex-1 text-xs text-fg-muted">
            {/* In the footer, not a toast: that would cover the button to go on. */}
            {busy && progress
              ? t("marketplace.downloading", { done: progress.done, total: progress.total })
              : installed > 0 && t("onboarding.installed", { count: installed })}
          </span>
          <Button variant="secondary" onClick={() => setIndex(index - 1)} disabled={busy || index === 0}>
            {t("onboarding.back")}
          </Button>
          <Button variant="primary" onClick={() => void next()} loading={busy}>
            {last ? t("onboarding.finish") : step.kind === "stacks" && chosen.size > 0 ? t("onboarding.install", { count: chosen.size }) : t("onboarding.next")}
          </Button>
        </div>
      }
    >
      <div className="flex h-[min(400px,calc(100dvh-180px))] flex-col gap-3">
        <div className="flex flex-col gap-1.5">
          <p className="text-xs text-fg-subtle">{t("onboarding.step", { current: index + 1, total: steps.length })}</p>
          <Progress value={(index + 1) / steps.length} label={t("onboarding.step", { current: index + 1, total: steps.length })} />
        </div>
        <div>
          <h3 className="text-sm font-medium text-fg">{title}</h3>
          {description && <p className="mt-0.5 text-[13px] text-fg-muted">{description}</p>}
        </div>
        <ScrollArea className="min-h-0 flex-1">{body}</ScrollArea>
      </div>
    </Modal>
  );
}
