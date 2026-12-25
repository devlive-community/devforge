import { Badge, IconButton, Input, Modal, ScrollArea, Select, Spinner, Switch, Textarea, cn, toast } from "@devforge/ui";
import { Lock, RotateCcw, Search } from "lucide-react";
import { useCallback, useEffect, useMemo, useState } from "react";
import { useTranslation } from "react-i18next";

import { core } from "../dfp.ts";
import { errorText } from "../errors.ts";
import { loadNamespaces, pluginText } from "../i18n.ts";
import { ACCOUNTS_PAGE, AccountsPage } from "../accounts/AccountsPage.tsx";
import { KEYMAP_PAGE, KeymapPage } from "../keymap/KeymapPage.tsx";
import { LICENSE_PAGE, LicensePage } from "../license/LicensePage.tsx";
import { PLUGINS_PAGE, PluginsPage } from "../plugins/PluginsPage.tsx";
import { PluginModule } from "../workbench/PluginModule.tsx";
import { controlFor, parseText, textOf, type Control, type Schema } from "./schema.ts";
import { searchSettings } from "./search.ts";
import { PersonalFolder } from "./PersonalFolder.tsx";
import { closeSettings, useSettings } from "./store.ts";
import { SYNC_PAGE, SyncPage } from "./SyncPage.tsx";
import { AiRoles } from "./AiRoles.tsx";
import { CapabilityRoutes } from "./CapabilityRoutes.tsx";
import { AgentHooks } from "./AgentHooks.tsx";
import { LiveTemplates } from "./LiveTemplates.tsx";
import { NetworkCheck } from "./NetworkCheck.tsx";
import { PathField } from "./PathField.tsx";
import { LanguageSelect } from "./LanguageSelect.tsx";
import { ThemeSelect } from "./ThemeSelect.tsx";
import { AgentFolder } from "./AgentFolder.tsx";
import { ToolWindowButtons } from "./ToolWindowButtons.tsx";
import { UpdateChannel } from "../updates/Updates.tsx";
import { TelemetryUsage } from "../telemetry/Telemetry.tsx";

interface PageInfo {
  id: string;
  plugin: string;
  title: string;
  parent: string | null;
  /** A page the plugin draws with its own UI module. */
  module?: { path: string; version: string };
}

export interface Property {
  key: string;
  schema: Schema;
  value: unknown;
  source: "default" | "user" | "project" | "policy";
  locked: boolean;
  invalid: boolean;
}

interface PageContent extends PageInfo {
  properties: Property[];
}

async function call<T>(method: string, params: unknown): Promise<T> {
  const client = await core();
  if (!client) throw new Error("no core");
  return client.request<T>(method, params);
}

/** Pages in tree order with their depth; pages under a missing parent sit at the top. */
function ordered(pages: PageInfo[]): { page: PageInfo; depth: number }[] {
  const ids = new Set(pages.map((p) => p.id));
  const out: { page: PageInfo; depth: number }[] = [];
  const visit = (parent: string | null, depth: number) => {
    for (const page of pages.filter((p) => (p.parent && ids.has(p.parent) ? p.parent : null) === parent)) {
      out.push({ page, depth });
      visit(page.id, depth + 1);
    }
  };
  visit(null, 0);
  return out;
}

function TextField({ control, property, disabled, onCommit }: { control: Control; property: Property; disabled: boolean; onCommit: (value: unknown) => void }) {
  const [text, setText] = useState(textOf(control, property.value));
  const [bad, setBad] = useState(false);
  useEffect(() => setText(textOf(control, property.value)), [control, property.value]);
  const commit = () => {
    const value = parseText(control, text);
    setBad(value === undefined);
    if (value !== undefined && JSON.stringify(value) !== JSON.stringify(property.value)) onCommit(value);
  };
  if (control.kind === "list" || control.kind === "json") {
    return (
      <Textarea
        mono
        rows={control.kind === "list" ? 3 : 5}
        value={text}
        onValueChange={setText}
        onBlur={commit}
        invalid={bad}
        disabled={disabled}
        className="w-72"
      />
    );
  }
  return (
    <Input
      value={text}
      onValueChange={setText}
      onBlur={commit}
      onKeyDown={(event) => {
        if (event.key === "Enter") commit();
      }}
      invalid={bad}
      disabled={disabled}
      className={control.kind === "number" ? "w-24" : "w-72"}
    />
  );
}

export function PropertyRow({ plugin, property, onSet }: { plugin: string; property: Property; onSet: (key: string, value: unknown) => void }) {
  const { t } = useTranslation();
  const control = useMemo(() => controlFor(property.schema), [property.schema]);
  const title = typeof property.schema.title === "string" ? pluginText(plugin, property.schema.title) : property.key;
  const description = typeof property.schema.description === "string" ? pluginText(plugin, property.schema.description) : null;
  const disabled = property.locked;
  let field;
  switch (control.kind) {
    case "switch":
      field = <Switch checked={property.value === true} disabled={disabled} onCheckedChange={(checked) => onSet(property.key, checked)} />;
      break;
    case "theme":
      field = <ThemeSelect value={property.value} disabled={disabled} onChange={(value) => onSet(property.key, value)} />;
      break;
    case "language":
      field = <LanguageSelect value={property.value} disabled={disabled} onChange={(value) => onSet(property.key, value)} />;
      break;
    case "networkCheck":
      field = <NetworkCheck value={property.value} disabled={disabled} onCommit={(value) => onSet(property.key, value)} />;
      break;
    case "telemetryUsage":
      field = <TelemetryUsage value={property.value} disabled={disabled} onChange={(checked) => onSet(property.key, checked)} />;
      break;
    case "updateChannel":
      field = (
        <UpdateChannel
          value={property.value}
          disabled={disabled}
          onChange={(value) => onSet(property.key, value)}
          options={control.options.map((option) => ({
            value: option.value,
            label: option.title ? pluginText(plugin, option.title) : option.value,
          }))}
        />
      );
      break;
    case "aiRoles":
      field = <AiRoles value={property.value} disabled={disabled} onChange={(value) => onSet(property.key, value)} />;
      break;
    case "agentHooks":
      field = <AgentHooks value={property.value} disabled={disabled} onChange={(value) => onSet(property.key, value)} />;
      break;
    case "liveTemplates":
      field = <LiveTemplates value={property.value} disabled={disabled} onChange={(value) => onSet(property.key, value)} />;
      break;
    case "toolWindowButtons":
      field = <ToolWindowButtons value={property.value} disabled={disabled} onChange={(value) => onSet(property.key, value)} />;
      break;
    case "agentFolder":
      field = <AgentFolder value={property.value} disabled={disabled} onCommit={(value) => onSet(property.key, value)} />;
      break;
    case "personalFolder":
      field = <PersonalFolder value={property.value} disabled={disabled} onCommit={(value) => onSet(property.key, value)} />;
      break;
    case "capabilityRoutes":
      field = <CapabilityRoutes value={property.value} disabled={disabled} onChange={(value) => onSet(property.key, value)} />;
      break;
    case "path":
      field = (
        <PathField
          settingKey={property.key}
          value={property.value}
          want={control.want}
          detects={control.detects}
          disabled={disabled}
          onCommit={(value) => onSet(property.key, value)}
        />
      );
      break;
    case "select":
      field = (
        <Select
          value={typeof property.value === "string" ? property.value : null}
          disabled={disabled}
          onValueChange={(value: string) => onSet(property.key, value)}
          options={control.options.map((option) => ({
            value: option.value,
            label: option.title ? pluginText(plugin, option.title) : option.value,
          }))}
          className="w-48"
        />
      );
      break;
    default:
      field = <TextField control={control} property={property} disabled={disabled} onCommit={(value) => onSet(property.key, value)} />;
  }
  return (
    <div className="flex items-start justify-between gap-6 border-b border-border py-3 last:border-b-0">
      <div className="min-w-0 flex-1">
        <div className="flex items-center gap-2 text-[13px] text-fg">
          {title}
          {property.source === "user" && <span aria-label={t("settings.modified")} className="size-1.5 rounded-full bg-primary" />}
          {property.locked && (
            <Badge tone="neutral">
              <Lock size={10} /> {t("settings.locked")}
            </Badge>
          )}
        </div>
        {description && <p className="mt-0.5 text-xs text-fg-muted">{description}</p>}
        {property.invalid && <p className="mt-0.5 text-xs text-warning">{t("settings.invalidStored")}</p>}
        <p className="mt-0.5 font-mono text-[11px] text-fg-subtle">{property.key}</p>
      </div>
      <div className={`flex shrink-0 gap-1 ${control.kind === "path" ? "items-start" : "items-center"}`}>
        {field}
        <IconButton
          size="sm"
          label={t("settings.reset")}
          icon={<RotateCcw size={13} />}
          disabled={disabled || property.source !== "user"}
          onClick={() => onSet(property.key, null)}
        />
      </div>
    </div>
  );
}

/** The settings dialog: pages declared by the platform and plugins, drawn from their schemas. */
export function SettingsDialog() {
  const { t } = useTranslation();
  const open = useSettings((state) => state.open);
  const requested = useSettings((state) => state.page);
  const [pages, setPages] = useState<PageInfo[]>([]);
  const [current, setCurrent] = useState<string | null>(null);
  const [content, setContent] = useState<PageContent | null>(null);

  // What is searched for, and every page's settings while something is.
  const [query, setQuery] = useState("");
  const [everything, setEverything] = useState<PageContent[] | null>(null);
  const searching = query.trim() !== "";
  useEffect(() => {
    if (!open) setQuery("");
  }, [open]);
  const loadAll = useCallback(async () => {
    try {
      setEverything(await call<PageContent[]>("settings/all", null));
    } catch (reason) {
      toast({ title: errorText(reason), tone: "danger" });
    }
  }, []);
  const found = useMemo(() => (searching && everything ? searchSettings<Property, PageContent>(everything, query, pluginText) : []), [searching, everything, query]);

  // Plugins switched on or off bring their pages or take them away.
  const [pluginsChanged, setPluginsChanged] = useState(0);
  useEffect(() => {
    if (!open) return;
    let stop: (() => void) | undefined;
    void core()?.then((client) => {
      stop = client.subscribe("plugins/changed", () => setPluginsChanged((n) => n + 1));
    });
    return () => stop?.();
  }, [open]);

  useEffect(() => {
    if (open && requested) setCurrent(requested);
  }, [open, requested]);

  useEffect(() => {
    if (!open) return;
    let live = true;
    call<PageInfo[]>("settings/pages", null).then(
      async (found) => {
        const client = await core();
        if (client) await loadNamespaces(client, found.map((p) => p.plugin));
        if (!live) return;
        setPages(found);
        // A page gone with its plugin leaves the first page showing.
        const fixed = (id: string) => id === ACCOUNTS_PAGE || id === KEYMAP_PAGE || id === PLUGINS_PAGE || id === LICENSE_PAGE || id === SYNC_PAGE || found.some((p) => p.id === id);
        setCurrent((id) => (id && fixed(id) ? id : (ordered(found)[0]?.page.id ?? null)));
      },
      (reason: unknown) => toast({ title: errorText(reason), tone: "danger" }),
    );
    return () => {
      live = false;
    };
  }, [open, pluginsChanged]);

  const own = current === ACCOUNTS_PAGE || current === KEYMAP_PAGE || current === PLUGINS_PAGE || current === LICENSE_PAGE || current === SYNC_PAGE;

  const loadPage = useCallback(async (id: string) => {
    try {
      setContent(await call<PageContent>("settings/page", { id }));
    } catch (reason) {
      toast({ title: errorText(reason), tone: "danger" });
    }
  }, []);

  const drawn = pages.find((page) => page.id === current && page.module);

  useEffect(() => {
    if (open && current && !own && !drawn) void loadPage(current);
  }, [open, current, own, loadPage, drawn]);

  // Changes made elsewhere (another window, a file) show at once.
  useEffect(() => {
    if (!open || !current || own) return;
    let stop: (() => void) | undefined;
    void core()?.then((client) => {
      stop = client.subscribe("settings/changed", () => void loadPage(current));
    });
    return () => stop?.();
  }, [open, current, own, loadPage]);

  // What is searched is asked for again whenever settings or plugins change meanwhile.
  useEffect(() => {
    if (!open || !searching) return;
    void loadAll();
    let stopped = false;
    let stop: (() => void) | undefined;
    void core()?.then((client) => {
      if (!stopped) stop = client.subscribe("settings/changed", () => void loadAll());
    });
    return () => {
      stopped = true;
      stop?.();
    };
  }, [open, searching, loadAll, pluginsChanged]);

  const show = (id: string) => {
    setQuery("");
    setCurrent(id);
  };
  const matches = (title: string) => !searching || title.toLowerCase().includes(query.trim().toLowerCase());

  const set = async (key: string, value: unknown) => {
    try {
      await call("settings/set", { key, value });
    } catch (reason) {
      toast({ title: errorText(reason), tone: "danger" });
    }
    if (searching) await loadAll();
    if (current && !own && !drawn) await loadPage(current);
  };

  return (
    <Modal open={open} onOpenChange={(next) => !next && closeSettings()} title={t("settings.title")} closeLabel={t("common.close")} size="xl" dismissible={false}>
      <div className="-mx-5 -mb-2 flex h-[min(600px,calc(100vh-112px))] border-t border-border">
        <div className="flex w-48 shrink-0 flex-col border-r border-border bg-surface-2">
        <div className="shrink-0 p-2 pb-0">
          <Input size="sm" type="search" leading={<Search size={12} />} aria-label={t("settings.search")} placeholder={t("settings.search")} value={query} onValueChange={setQuery} />
        </div>
        <nav aria-label={t("settings.pageList")} className="min-h-0 flex-1 space-y-1 overflow-auto p-2">
          {ordered(pages)
            .filter(({ page }) => matches(pluginText(page.plugin, page.title)) || found.some((f) => f.id === page.id))
            .map(({ page, depth }) => (
            <button
              key={page.id}
              type="button"
              aria-current={!searching && page.id === current ? "page" : undefined}
              onClick={() => show(page.id)}
              style={{ paddingLeft: 8 + depth * 12 }}
              className={cn(
                "flex h-control-md w-full cursor-default items-center rounded-control pr-2 text-left text-[13px] outline-none focus-visible:ring-2 focus-visible:ring-ring",
                !searching && page.id === current ? "bg-active font-medium text-fg" : "text-fg-muted hover:bg-hover",
              )}
            >
              <span className="truncate">{pluginText(page.plugin, page.title)}</span>
            </button>
          ))}
          {[
            { id: ACCOUNTS_PAGE, title: t("accounts.title") },
            { id: KEYMAP_PAGE, title: t("keymap.title") },
            { id: PLUGINS_PAGE, title: t("plugins.title") },
            { id: LICENSE_PAGE, title: t("license.title") },
            { id: SYNC_PAGE, title: t("settings.sync.title") },
          ].filter((entry) => matches(entry.title)).map((entry) => (
            <button
              key={entry.id}
              type="button"
              aria-current={!searching && current === entry.id ? "page" : undefined}
              onClick={() => show(entry.id)}
              className={cn(
                "flex h-control-md w-full cursor-default items-center rounded-control px-2 text-left text-[13px] outline-none focus-visible:ring-2 focus-visible:ring-ring",
                !searching && current === entry.id ? "bg-active font-medium text-fg" : "text-fg-muted hover:bg-hover",
              )}
            >
              <span className="truncate">{entry.title}</span>
            </button>
          ))}
        </nav>
        </div>
        {searching ? (
          <ScrollArea className="flex-1 px-5">
            {!everything ? (
              <div className="flex h-full items-center justify-center">
                <Spinner className="size-4" />
              </div>
            ) : found.length === 0 ? (
              <p className="py-6 text-[13px] text-fg-muted">{t("settings.noneFound")}</p>
            ) : (
              found.map((page) => (
                <div key={page.id} className="py-2">
                  <h3 className="py-2 text-sm font-semibold text-fg">{pluginText(page.plugin, page.title)}</h3>
                  {page.properties.map((property) => (
                    <PropertyRow key={property.key} plugin={page.plugin} property={property} onSet={(key, value) => void set(key, value)} />
                  ))}
                </div>
              ))
            )}
          </ScrollArea>
        ) : current === PLUGINS_PAGE ? (
          <div className="flex min-w-0 flex-1 flex-col">
            <PluginsPage settingsOf={(plugin) => ordered(pages).find(({ page }) => page.plugin === plugin)?.page.id ?? null} onSettings={setCurrent} />
          </div>
        ) : drawn?.module ? (
          <div className="flex min-w-0 flex-1 flex-col">
            <PluginModule key={drawn.id} plugin={drawn.plugin} module={drawn.module.path} version={drawn.module.version} />
          </div>
        ) : (
        <ScrollArea className="flex-1 px-5">
          {current === ACCOUNTS_PAGE ? (
            <AccountsPage />
          ) : current === KEYMAP_PAGE ? (
            <KeymapPage />
          ) : current === LICENSE_PAGE ? (
            <LicensePage />
          ) : current === SYNC_PAGE ? (
            <SyncPage />
          ) : !content ? (
            <div className="flex h-full items-center justify-center">
              <Spinner className="size-4" />
            </div>
          ) : content.properties.length === 0 ? (
            <p className="py-6 text-[13px] text-fg-muted">{t("settings.noSettings")}</p>
          ) : (
            <div className="py-2">
              <h3 className="py-2 text-sm font-semibold text-fg">{pluginText(content.plugin, content.title)}</h3>
              {content.properties.map((property) => (
                <PropertyRow key={property.key} plugin={content.plugin} property={property} onSet={(key, value) => void set(key, value)} />
              ))}
            </div>
          )}
        </ScrollArea>
        )}
      </div>
    </Modal>
  );
}
