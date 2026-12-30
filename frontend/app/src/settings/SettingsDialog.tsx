import { Badge, Button, IconButton, Input, Modal, ScrollArea, Select, Spinner, Switch, Tabs, Textarea, cn, toast } from "@devforge/ui";
import { Lock, RotateCcw, Search } from "lucide-react";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";

import type { DfpError } from "@devforge/protocol";

import { Loading } from "../chrome/Loading.tsx";
import { core, follow } from "../dfp.ts";
import { errorText } from "../errors.ts";
import { loadNamespaces, pluginText } from "../i18n.ts";
import { ACCOUNTS_PAGE, AccountsPage } from "../accounts/AccountsPage.tsx";
import { KEYMAP_PAGE, KeymapPage } from "../keymap/KeymapPage.tsx";
import { LICENSE_PAGE, LicensePage } from "../license/LicensePage.tsx";
import { PLUGINS_PAGE, PluginsPage } from "../plugins/PluginsPage.tsx";
import { problemText } from "../plugins/problems.ts";
import { PluginModule } from "../workbench/PluginModule.tsx";
import { guestsOf, hostOf, placeOf } from "./pages.ts";
import { controlFor, speakerOf, parseText, textOf, type Control, type Schema } from "./schema.ts";
import { searchSettings } from "./search.ts";
import { PersonalFolder } from "./PersonalFolder.tsx";
import { closeSettings, useSettings } from "./store.ts";
import { SYNC_PAGE, SyncPage } from "./SyncPage.tsx";
import { AiRoles } from "./AiRoles.tsx";
import { CapabilityRoutes } from "./CapabilityRoutes.tsx";
import { AgentHooks } from "./AgentHooks.tsx";
import { ContextSizes } from "./ContextSizes.tsx";
import { ModelPrices } from "./ModelPrices.tsx";
import { FileTemplates } from "./FileTemplates.tsx";
import { LiveTemplates } from "./LiveTemplates.tsx";
import { NetworkCheck } from "./NetworkCheck.tsx";
import { PathField } from "./PathField.tsx";
import { FileTypes } from "./FileTypes.tsx";
import { PreviewLayouts } from "./PreviewLayouts.tsx";
import { LanguageSelect } from "./LanguageSelect.tsx";
import { SchemeSelect } from "../keymap/SchemeSelect.tsx";
import { IconThemeSelect } from "./IconThemeSelect.tsx";
import { ThemeSelect } from "./ThemeSelect.tsx";
import { AgentExtras } from "./AgentExtras.tsx";
import { AgentFolder } from "./AgentFolder.tsx";
import { ToolWindowButtons } from "./ToolWindowButtons.tsx";
import { UpdateChannel } from "../updates/Updates.tsx";
import { TelemetryUsage } from "../telemetry/Telemetry.tsx";

interface PageInfo {
  id: string;
  plugin: string;
  title: string;
  parent: string | null;
  /** The group of the parent that shows its settings. */
  group?: string;
  groups?: { id: string; title: string }[];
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

/** A plugin, as far as it says where its settings would be and why they are not there. */
interface PluginState {
  id: string;
  label: string;
  problem: DfpError | null;
  settings: { page: string; group: string; label: string } | null;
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

function TextField({ title, control, property, disabled, onCommit }: { title: string; control: Control; property: Property; disabled: boolean; onCommit: (value: unknown) => void }) {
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
        aria-label={title}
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
      aria-label={title}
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
  const speaker = speakerOf(plugin, property.schema);
  const title = typeof property.schema.title === "string" ? pluginText(speaker, property.schema.title) : property.key;
  const description = typeof property.schema.description === "string" ? pluginText(speaker, property.schema.description) : null;
  const disabled = property.locked;
  let field;
  switch (control.kind) {
    case "switch":
      field = <Switch aria-label={title} checked={property.value === true} disabled={disabled} onCheckedChange={(checked) => onSet(property.key, checked)} />;
      break;
    case "keymap":
      field = <SchemeSelect value={property.value} disabled={disabled} onChange={(value) => onSet(property.key, value)} />;
      break;
    case "theme":
      field = <ThemeSelect value={property.value} disabled={disabled} onChange={(value) => onSet(property.key, value)} />;
      break;
    case "iconTheme":
      field = <IconThemeSelect value={property.value} disabled={disabled} onChange={(value) => onSet(property.key, value)} />;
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
    case "modelPrices":
      field = <ModelPrices value={property.value} disabled={disabled} onChange={(value) => onSet(property.key, value)} />;
      break;
    case "contextSizes":
      field = <ContextSizes value={property.value} disabled={disabled} onChange={(value) => onSet(property.key, value)} />;
      break;
    case "liveTemplates":
      field = <LiveTemplates value={property.value} disabled={disabled} onChange={(value) => onSet(property.key, value)} />;
      break;
    case "fileTemplates":
      field = <FileTemplates plugin={plugin} label={title} builtIn={control.builtIn} value={property.value} disabled={disabled} onChange={(value) => onSet(property.key, value)} />;
      break;
    case "toolWindowButtons":
      field = <ToolWindowButtons value={property.value} disabled={disabled} onChange={(value) => onSet(property.key, value)} />;
      break;
    case "fileTypes":
      field = <FileTypes value={property.value} disabled={disabled} onChange={(value) => onSet(property.key, value)} />;
      break;
    case "previews":
      field = <PreviewLayouts value={property.value} disabled={disabled} onChange={(value) => onSet(property.key, value)} />;
      break;
    case "agentFolder":
      field = <AgentFolder value={property.value} disabled={disabled} onCommit={(value) => onSet(property.key, value)} />;
      break;
    case "agentExtras":
      field = <AgentExtras disabled={disabled} onFolder={(folder) => onSet("ai.agentFolder", folder)} onChanging={(files) => onSet("ai.changingAgents", files)} onOff={(files) => onSet("ai.extrasOff", files)} />;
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
      field = <TextField title={title} control={control} property={property} disabled={disabled} onCommit={(value) => onSet(property.key, value)} />;
  }
  return (
    <div className={`flex border-b border-border py-3 last:border-b-0 ${control.kind === "capabilityRoutes" ? "flex-col gap-3" : "items-start justify-between gap-6"}`}>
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
      <div className={`flex shrink-0 gap-1 ${control.kind === "path" || control.kind === "capabilityRoutes" ? "items-start" : "items-center"}`}>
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

function Section({ content, onSet }: { content: PageContent; onSet: (key: string, value: unknown) => void }) {
  return (
    <>
      <h3 className="py-2 text-sm font-semibold text-fg">{pluginText(content.plugin, content.title)}</h3>
      {content.properties.map((property) => (
        <PropertyRow key={property.key} plugin={content.plugin} property={property} onSet={onSet} />
      ))}
    </>
  );
}

/** A page in groups: its own settings, then those of plugins, or why a plugin has none there. */
function GroupedPage({
  contents,
  absent,
  plugins,
  group,
  onGroup,
  onAccounts,
  onSet,
}: {
  contents: PageContent[];
  absent: PluginState[];
  plugins: PluginState[];
  group: string | null;
  onGroup: (group: string) => void;
  onAccounts: () => void;
  onSet: (key: string, value: unknown) => void;
}) {
  const { t } = useTranslation();
  const [page, ...guests] = contents;
  if (!page) return null;
  const first = page.groups?.[0]?.id;
  const parts = (page.groups ?? [])
    .map(({ id, title }) => ({
      id,
      title,
      own: page.properties.filter(({ schema }) => (typeof schema["x-group"] === "string" ? schema["x-group"] : first) === id),
      guests: guests.filter((guest) => guest.group === id),
      absent: absent.filter((plugin) => plugin.settings?.group === id),
    }))
    .filter((part) => part.own.length + part.guests.length + part.absent.length > 0);
  const chosen = parts.find((part) => part.id === group) ?? parts[0];
  if (!chosen) return null;
  const title = pluginText(page.plugin, page.title);
  return (
    <div className="flex min-w-0 flex-1 flex-col">
      <h3 className="shrink-0 px-5 pt-4 pb-1 text-sm font-semibold text-fg">{title}</h3>
      <Tabs
        value={chosen.id}
        onValueChange={onGroup}
        aria-label={title}
        items={parts.map((part) => ({ value: part.id, label: pluginText(page.plugin, part.title) }))}
        className="shrink-0 px-4"
      />
      <ScrollArea key={chosen.id} className="flex-1 px-5">
        <div className="pb-2">
          {page.id === "ai" && chosen.id === "models" && (
            <div className="flex items-center justify-between gap-6 border-b border-border py-3">
              <p className="text-xs text-fg-muted">{t("settings.ai.keys")}</p>
              <Button size="sm" variant="secondary" onClick={onAccounts}>
                {t("settings.ai.openKeys")}
              </Button>
            </div>
          )}
          {chosen.own.map((property) => (
            <PropertyRow key={property.key} plugin={page.plugin} property={property} onSet={onSet} />
          ))}
          {chosen.guests.map((guest) => (
            <section key={guest.id} aria-label={pluginText(guest.plugin, guest.title)} className="pt-3">
              <Section content={guest} onSet={onSet} />
            </section>
          ))}
          {chosen.absent.map((plugin) => (
            <section key={plugin.id} aria-label={plugin.settings?.label} className="pt-3">
              <h3 className="py-2 text-sm font-semibold text-fg">{plugin.settings?.label}</h3>
              {plugin.problem && <p className="pb-3 text-xs text-fg-muted">{problemText(plugin.problem, plugins)}</p>}
            </section>
          ))}
        </div>
      </ScrollArea>
    </div>
  );
}

/** The settings dialog: pages declared by the platform and plugins, drawn from their schemas. */
export function SettingsDialog() {
  const { t } = useTranslation();
  const open = useSettings((state) => state.open);
  const requested = useSettings((state) => state.page);
  const [pages, setPages] = useState<PageInfo[]>([]);
  // Why the list of pages did not come, and how often it was asked for again.
  const [failure, setFailure] = useState<string | null>(null);
  const [retried, setRetried] = useState(0);
  const listed = useRef(false);
  const [current, setCurrent] = useState<string | null>(null);
  // The page shown, and those shown within it.
  const [contents, setContents] = useState<PageContent[] | null>(null);
  // The page whose settings could not be read, and why.
  const [broken, setBroken] = useState<{ page: string; reason: string } | null>(null);
  const place = useMemo(() => (current ? placeOf(pages, current) : null), [pages, current]);
  const shown = place?.page ?? null;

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
    return follow("plugins/changed", () => setPluginsChanged((n) => n + 1));
  }, [open]);

  useEffect(() => {
    if (!open || !requested) return;
    setCurrent(requested);
    // Asked for once: the same page can be asked for again after looking at another.
    useSettings.setState({ page: null });
  }, [open, requested]);

  useEffect(() => {
    if (!open) return;
    let live = true;
    setFailure(null);
    call<PageInfo[]>("settings/pages", null).then(
      async (found) => {
        const client = await core();
        if (client) await loadNamespaces(client, found.map((p) => p.plugin));
        if (!live) return;
        listed.current = true;
        setPages(found);
        // A page gone with its plugin leaves the first page showing.
        const fixed = (id: string) => id === ACCOUNTS_PAGE || id === KEYMAP_PAGE || id === PLUGINS_PAGE || id === LICENSE_PAGE || id === SYNC_PAGE || found.some((p) => p.id === placeOf(found, id).page);
        setCurrent((id) => (id && fixed(id) ? id : (ordered(found)[0]?.page.id ?? null)));
      },
    ).catch((reason: unknown) => {
      if (!live) return;
      setFailure(errorText(reason));
      // The list shown before stays, only not up to date.
      if (listed.current) toast({ title: errorText(reason), tone: "danger" });
    });
    return () => {
      live = false;
    };
  }, [open, pluginsChanged, retried]);

  const own = current === ACCOUNTS_PAGE || current === KEYMAP_PAGE || current === PLUGINS_PAGE || current === LICENSE_PAGE || current === SYNC_PAGE;

  // An answer that comes after another page was chosen is not shown on that page.
  const chosen = useRef(shown);
  chosen.current = shown;
  const loadPage = useCallback(async (id: string) => {
    try {
      const found = await Promise.all([id, ...guestsOf(pages, id).map((guest) => guest.id)].map((one) => call<PageContent>("settings/page", { id: one })));
      if (chosen.current !== id) return;
      setContents(found);
      setBroken(null);
    } catch (reason) {
      toast({ title: errorText(reason), tone: "danger" });
      if (chosen.current === id) setBroken({ page: id, reason: errorText(reason) });
    }
  }, [pages]);
  // The page shown before gives way to the mark only when the chosen one takes its time.
  const awaited = !own && shown !== null && contents?.[0]?.id !== shown;
  const [late, setLate] = useState(false);
  useEffect(() => {
    setLate(false);
    if (!awaited) return;
    const timer = setTimeout(() => setLate(true), 150);
    return () => clearTimeout(timer);
  }, [awaited, shown]);
  const missing = awaited && (late || broken?.page === shown);

  const drawn = pages.find((page) => page.id === shown && page.module);
  // `page#part` says it as well, for a button of a notice.
  const asked = useSettings((state) => state.part);
  const part = asked ?? (drawn ? (place?.group ?? null) : null);
  const given = useMemo(() => ({ part }), [part]);

  // Before the pages are known it is not known where one is shown.
  const known = pages.length > 0;
  useEffect(() => {
    if (open && known && shown && !own && !drawn) void loadPage(shown);
  }, [open, known, shown, own, loadPage, drawn]);

  // Plugins that would have settings on the page, were they working.
  const [plugins, setPlugins] = useState<PluginState[]>([]);
  const grouped = Boolean(pages.find((page) => page.id === shown)?.groups);
  useEffect(() => {
    if (!open || !grouped) return;
    let live = true;
    call<PluginState[]>("plugins/list", { query: "" }).then(
      (found) => live && setPlugins(found),
      () => {},
    );
    return () => {
      live = false;
    };
  }, [open, grouped, pluginsChanged]);

  // Changes made elsewhere (another window, a file) show at once.
  useEffect(() => {
    if (!open || !known || !shown || own || drawn) return;
    return follow("settings/changed", () => void loadPage(shown));
  }, [open, known, shown, own, loadPage, drawn]);

  // What is searched is asked for again whenever settings or plugins change meanwhile.
  useEffect(() => {
    if (!open || !searching) return;
    void loadAll();
    return follow("settings/changed", () => void loadAll());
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
    if (shown && !own && !drawn) await loadPage(shown);
  };

  return (
    <Modal open={open} onOpenChange={(next) => !next && closeSettings()} title={t("settings.title")} closeLabel={t("common.close")} size="xl" dismissible={false}>
      <div className="-mx-5 -mb-2 flex h-[min(600px,calc(100vh-112px))] border-t border-border">
        <div className="flex w-48 shrink-0 flex-col border-r border-border bg-surface-2">
        <div className="shrink-0 p-2 pb-0">
          <Input size="sm" type="search" leading={<Search size={12} />} aria-label={t("settings.search")} placeholder={t("settings.search")} value={query} onValueChange={setQuery} />
        </div>
        {/* The list shows once it is whole: pages of plugins do not push the others down. */}
        {!known && failure === null ? (
          <div role="status" className="flex min-h-0 flex-1 items-center justify-center gap-2 text-xs text-fg-muted">
            <Spinner className="size-4" />
            {t("view.loading")}
          </div>
        ) : (
        <nav aria-label={t("settings.pageList")} className="min-h-0 flex-1 space-y-1 overflow-auto p-2">
          {ordered(pages)
            .filter(({ page }) => !hostOf(pages, page))
            .filter(({ page }) => matches(pluginText(page.plugin, page.title)) || found.some((f) => placeOf(pages, f.id).page === page.id))
            .map(({ page, depth }) => (
            <button
              key={page.id}
              type="button"
              aria-current={!searching && page.id === shown ? "page" : undefined}
              onClick={() => show(page.id)}
              style={{ paddingLeft: 8 + depth * 12 }}
              className={cn(
                "flex h-control-md w-full cursor-default items-center rounded-control pr-2 text-left text-[13px] outline-none focus-visible:ring-2 focus-visible:ring-ring",
                !searching && page.id === shown ? "bg-active font-medium text-fg" : "text-fg-muted hover:bg-hover",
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
        )}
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
            <PluginModule key={`${drawn.id} ${part ?? ""}`} plugin={drawn.plugin} module={drawn.module.path} version={drawn.module.version} given={given} />
          </div>
        ) : !own && !missing && contents?.[0]?.groups ? (
          <GroupedPage
            contents={contents}
            absent={plugins.filter((plugin) => plugin.problem && plugin.settings?.page === shown)}
            plugins={plugins}
            group={place?.group ?? null}
            onGroup={(group) => setCurrent(`${contents[0]?.id}#${group}`)}
            onAccounts={() => setCurrent(ACCOUNTS_PAGE)}
            onSet={(key, value) => void set(key, value)}
          />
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
          ) : !known && failure !== null ? (
            <div role="alert" className="flex h-full flex-col items-center justify-center gap-3">
              <p className="max-w-80 text-center text-[13px] text-fg-muted">{failure}</p>
              <Button size="sm" variant="secondary" onClick={() => setRetried((n) => n + 1)}>
                {t("view.retry")}
              </Button>
            </div>
          ) : awaited && broken?.page === shown ? (
            <div role="alert" className="flex h-full flex-col items-center justify-center gap-3">
              <p className="max-w-80 text-center text-[13px] text-fg-muted">{broken.reason}</p>
              <Button size="sm" variant="secondary" onClick={() => shown && void loadPage(shown)}>
                {t("view.retry")}
              </Button>
            </div>
          ) : missing || !contents?.[0] ? (
            <div className="flex h-full items-center justify-center">
              {/* While the list loads, that says so. */}
              {known ? <Loading /> : <Spinner className="size-4" />}
            </div>
          ) : contents[0].properties.length === 0 ? (
            <p className="py-6 text-[13px] text-fg-muted">{t("settings.noSettings")}</p>
          ) : (
            <div className="py-2">
              <Section content={contents[0]} onSet={(key, value) => void set(key, value)} />
            </div>
          )}
        </ScrollArea>
        )}
      </div>
    </Modal>
  );
}
