import type { DfpError } from "@devforge/protocol";
import { Badge, Button, Empty, Input, ScrollArea, Spinner, toast } from "@devforge/ui";
import { RefreshCw, Search, ShieldAlert, Store } from "lucide-react";
import { useCallback, useEffect, useState } from "react";
import { useTranslation } from "react-i18next";

import { core, follow } from "../dfp.ts";
import { errorText } from "../errors.ts";
import i18n from "../i18n.ts";
import { LICENSE_PAGE } from "../license/LicensePage.tsx";
import { openSettings } from "../settings/store.ts";

interface RepositoryView {
  id: string;
  name: string;
  url: string;
  problem: DfpError | null;
}

interface RevokedView {
  id: string;
  label: string;
  version: string;
  reason: string;
}

export interface MarketView {
  repositories: RepositoryView[];
  revoked: RevokedView[];
  /** Plugins that used to ship with the application and are still to be downloaded. */
  moved: number;
  updates: number;
  refreshed: boolean;
}

interface Entry {
  id: string;
  name: string;
  description: string | null;
  vendor: string | null;
  category: string | null;
  edition: string;
  version: string;
  repository: string;
  path: string;
  size: number;
  installed: string | null;
  update: boolean;
  /** Needs a license that is not held. */
  locked: boolean;
}

/** How far the download of a package, with what comes with it, is. */
interface Download {
  path: string;
  done: number;
  total: number;
}

async function call<T>(method: string, params: unknown): Promise<T> {
  const client = await core();
  if (!client) throw new Error("no core");
  return client.request<T>(method, params);
}

/** The marketplace's state, kept current as the core refreshes it. */
export function useMarket(): MarketView | null {
  const [view, setView] = useState<MarketView | null>(null);
  useEffect(() => {
    void call<MarketView>("marketplace/state", null).then(setView, () => {});
    return follow("marketplace/changed", (next) => setView(next as MarketView));
  }, []);
  return view;
}

/** Tells about plugins that used to ship with the application, while they are downloaded. */
export async function connectMovedPlugins(): Promise<void> {
  const client = await core();
  client?.subscribe("marketplace/adopting", (event) => {
    const news = event as { state: "started"; count: number } | { state: "finished"; installed: number; failed: { name: string }[] };
    if (news.state === "started") {
      toast({ title: i18n.t("marketplace.adopting", { count: news.count }), tone: "info" });
      return;
    }
    if (news.installed > 0) toast({ title: i18n.t("marketplace.adopted", { count: news.installed }), tone: "success" });
    if (news.failed.length > 0) {
      toast({ title: i18n.t("marketplace.adoptFailed", { plugins: news.failed.map((plugin) => plugin.name).join(", ") }), tone: "warning" });
    }
  });
}

/** Installed plugins a repository revoked: they were switched off, and why. */
export function RevokedNotice({ revoked }: { revoked: RevokedView[] }) {
  const { t } = useTranslation();
  if (revoked.length === 0) return null;
  return (
    <div role="alert" className="mb-2 flex items-start gap-2 rounded-control bg-danger-soft p-2 text-xs text-danger">
      <ShieldAlert size={14} className="mt-0.5 shrink-0" />
      <div>
        <div className="font-medium">{t("marketplace.revokedTitle")}</div>
        <ul>
          {revoked.map((plugin) => (
            <li key={`${plugin.id}@${plugin.version}`}>{t("marketplace.revokedItem", { name: plugin.label, version: plugin.version, reason: plugin.reason })}</li>
          ))}
        </ul>
      </div>
    </div>
  );
}

/**
 * Plugins on offer in the plugin repositories. Installing downloads the package and hands it to
 * `onReview`, the same review as a package from disk.
 */
export function Marketplace({ view, busy, onReview }: { view: MarketView | null; busy: boolean; onReview: (staged: unknown) => void }) {
  const { t, i18n: active } = useTranslation();
  const [query, setQuery] = useState("");
  const [entries, setEntries] = useState<Entry[] | null>(null);
  const [loading, setLoading] = useState<string | null>(null);
  const [refreshing, setRefreshing] = useState(false);
  const [download, setDownload] = useState<Download | null>(null);

  useEffect(() => follow("marketplace/progress", (next) => setDownload(next as Download)), []);

  const load = useCallback(async () => {
    try {
      setEntries(await call<Entry[]>("marketplace/list", { query, locale: active.language }));
    } catch (reason) {
      toast({ title: errorText(reason), tone: "danger" });
    }
  }, [query, active.language]);

  useEffect(() => {
    void load();
  }, [load, view]);

  // What is installed changes what is offered as an update.
  useEffect(() => follow("plugins/changed", () => void load()), [load]);

  const refresh = async () => {
    setRefreshing(true);
    try {
      await call<MarketView>("marketplace/refresh", null);
    } catch (reason) {
      toast({ title: errorText(reason), tone: "danger" });
    } finally {
      setRefreshing(false);
    }
  };

  const install = async (entry: Entry) => {
    setLoading(entry.id);
    try {
      onReview(await call<unknown>("marketplace/install", { repository: entry.repository, path: entry.path, locale: active.language }));
    } catch (reason) {
      toast({ title: errorText(reason), tone: "danger" });
    } finally {
      setLoading(null);
      setDownload(null);
    }
  };

  if (view && view.repositories.length === 0) {
    return (
      <Empty
        icon={<Store size={24} />}
        title={t("marketplace.noRepositories")}
        description={t("marketplace.noRepositoriesHint")}
        action={<Button onClick={() => openSettings("marketplace")}>{t("marketplace.addRepository")}</Button>}
      />
    );
  }

  const problems = view?.repositories.filter((r) => r.problem) ?? [];
  return (
    <div className="flex min-h-0 flex-1 flex-col">
      <div className="flex items-center gap-2 py-2">
        <Input
          type="search"
          aria-label={t("marketplace.search")}
          placeholder={t("marketplace.search")}
          leading={<Search size={14} />}
          value={query}
          onValueChange={setQuery}
          className="flex-1"
        />
        <Button onClick={() => void refresh()} loading={refreshing} disabled={busy}>
          <RefreshCw size={14} /> {t("marketplace.refresh")}
        </Button>
      </div>
      {problems.map((repository) => (
        <div key={repository.id} className="pb-2 text-xs text-warning">
          {t("marketplace.unreachable", { name: repository.name, reason: errorText(repository.problem) })}
        </div>
      ))}
      {view && view.moved > 0 && <div className="pb-2 text-xs text-fg-muted">{t("marketplace.moved", { count: view.moved })}</div>}
      <ScrollArea className="-mx-5 flex-1 border-t border-border px-5">
        {!entries || (view && !view.refreshed && entries.length === 0) ? (
          <div className="flex h-full items-center justify-center">
            <Spinner className="size-4" />
          </div>
        ) : entries.length === 0 ? (
          <p className="py-6 text-center text-[13px] text-fg-muted">{t("marketplace.none")}</p>
        ) : (
          <ul aria-label={t("marketplace.title")}>
            {entries.map((entry) => (
              <li key={entry.id} className="flex items-center gap-3 border-b border-border py-2.5 last:border-b-0">
                <div className="min-w-0 flex-1">
                  <div className="flex items-center gap-2 text-[13px] text-fg">
                    <span className="truncate font-medium" title={entry.name}>{entry.name}</span>
                    <span className="text-xs text-fg-muted">{entry.version}</span>
                    {entry.edition !== "community" && <Badge tone="primary">{t("marketplace.edition", { edition: entry.edition === "ultimate" ? "Ultimate" : entry.edition })}</Badge>}
                    {entry.installed && !entry.update && <Badge tone="neutral">{t("marketplace.installed")}</Badge>}
                  </div>
                  {entry.description && <div className="truncate text-xs text-fg-muted" title={entry.description}>{entry.description}</div>}
                  <div className="truncate text-[11px] text-fg-subtle">
                    {[entry.vendor, entry.id].filter(Boolean).join(" · ")}
                  </div>
                </div>
                {loading === entry.id && download?.path === entry.path && download.total > 1 && (
                  <span role="status" className="shrink-0 text-xs text-fg-muted">
                    {t("marketplace.downloading", { done: download.done, total: download.total })}
                  </span>
                )}
                {entry.locked && (!entry.installed || entry.update) && (
                  <Button size="sm" variant="secondary" title={t("marketplace.locked")} disabled={busy} onClick={() => openSettings(LICENSE_PAGE)}>
                    {t("marketplace.activate")}
                  </Button>
                )}
                {!entry.locked && (!entry.installed || entry.update) && (
                  <Button size="sm" variant={entry.update ? "primary" : "secondary"} loading={loading === entry.id} disabled={busy || loading !== null} onClick={() => void install(entry)}>
                    {entry.update ? t("marketplace.updateTo", { version: entry.version }) : t("plugins.install")}
                  </Button>
                )}
              </li>
            ))}
          </ul>
        )}
      </ScrollArea>
    </div>
  );
}
