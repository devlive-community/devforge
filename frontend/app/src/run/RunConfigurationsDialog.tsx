// The run configurations dialog: the project's configurations on the left, the chosen one's
// form (drawn from its type's schema) on the right. Changes stay drafts until applied.

import { Badge, Button, IconButton, Input, Modal, cn, toast } from "@devforge/ui";
import { FolderOpen, TriangleAlert } from "lucide-react";
import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";

import { errorMessage, errorText } from "../errors.ts";
import { pluginText } from "../i18n.ts";
import type { Schema } from "../settings/schema.ts";
import { defaultsOf, fieldsOf, uniqueName } from "../forms/fields.ts";
import { SchemaField, type Choice, type FieldSources } from "../forms/SchemaField.tsx";
import { AddMenu } from "./AddMenu.tsx";
import { GROUP_TYPE } from "./group.ts";
import { OrderedNames } from "./OrderedNames.tsx";
import { TargetField } from "./Targets.tsx";
import {
  applyListing,
  call,
  closeConfigurations,
  run,
  select,
  useRun,
  type Configuration,
  type RunType,
} from "./store.ts";

interface Draft {
  /** Stays the same while it is edited: the saved name's, or a new one's own. */
  key: string;
  /** The name it is saved under; `null` for one not saved yet. */
  saved: string | null;
  configuration: Configuration;
}

const savedKey = (name: string) => `saved:${name}`;
let drafted = 0;

function typeTitle(type: RunType | undefined, id: string): string {
  return type ? pluginText(type.plugin, type.title) : id;
}

/** Where the form of a configuration gets choices and paths. */
function sourcesOf({ type, name }: Configuration): FieldSources {
  return {
    choices: async (key, options) => {
      const choices = (await call<Choice[]>("run/choices", { type, key, options })) ?? [];
      // A group does not start itself.
      return type === GROUP_TYPE ? choices.filter((choice) => choice.value !== name) : choices;
    },
    pick: async (kind) => (await call<string | null>("run/pick", { kind })) ?? null,
  };
}

export function RunConfigurationsDialog() {
  const { t } = useTranslation();
  const editing = useRun((state) => state.editing);
  const types = useRun((state) => state.types);
  const configurations = useRun((state) => state.configurations);
  const problems = useRun((state) => state.problems);
  const temporary = useRun((state) => state.temporary);
  const [drafts, setDrafts] = useState<Draft[]>([]);
  const [current, setCurrent] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [envFiles, setEnvFiles] = useState<string[]>([]);

  // Each opening starts from what is saved.
  useEffect(() => {
    if (!editing.open) return;
    setDrafts([]);
    setError(null);
    setCurrent(editing.name === null ? null : savedKey(editing.name));
    call<string[]>("run/envFiles").then(setEnvFiles, () => setEnvFiles([]));
  }, [editing.open, editing.name]);

  const saved: Draft[] = configurations.map((configuration) => ({
    key: savedKey(configuration.name),
    saved: configuration.name,
    configuration,
  }));
  const rows: Draft[] = [
    ...saved.map((row) => drafts.find((d) => d.saved === row.saved) ?? row),
    ...drafts.filter((d) => d.saved === null),
  ];
  const selected = rows.find((row) => row.key === current) ?? rows[0];
  // A temporary configuration is kept only once saved.
  const isDirty = (row: Draft) =>
    row.saved === null ||
    temporary.includes(row.saved) ||
    JSON.stringify(row.configuration) !==
      JSON.stringify(configurations.find((c) => c.name === row.saved));
  const type = selected
    ? types.find((ty) => ty.id === selected.configuration.type)
    : undefined;

  const update = (
    row: Draft,
    change: (configuration: Configuration) => Configuration,
  ) => {
    const next = { ...row, configuration: change(row.configuration) };
    setDrafts((all) => [...all.filter((d) => d.key !== row.key), next]);
    setError(null);
  };

  const set = (row: Draft, key: "before" | "envFiles", names: string[]) =>
    update(row, ({ [key]: _before, ...c }) => (names.length > 0 ? { ...c, [key]: names } : c));

  const browseEnvFile = async (row: Draft) => {
    try {
      const picked = await call<string | null>("run/pick", { kind: "file" });
      const names = row.configuration.envFiles ?? [];
      if (picked && !names.includes(picked)) set(row, "envFiles", [...names, picked]);
    } catch (reason) {
      toast({ title: errorText(reason), tone: "danger" });
    }
  };

  const add = (runType: RunType) => {
    const name = uniqueName(
      t("run.dialog.unnamed"),
      rows.map((r) => r.configuration.name),
    );
    drafted += 1;
    const draft: Draft = {
      key: `new:${drafted}`,
      saved: null,
      configuration: {
        name,
        type: runType.id,
        options: defaultsOf(runType.schema),
      },
    };
    setDrafts((all) => [...all, draft]);
    setCurrent(draft.key);
    setError(null);
  };

  /** Saves `row`; its name once saved, or null if it could not be. */
  const apply = async (row: Draft): Promise<string | null> => {
    setBusy(true);
    try {
      const listing = await call<{
        configurations: Configuration[];
        problems: [];
      }>("run/save", {
        configuration: row.configuration,
        previous: row.saved,
      });
      applyListing(listing);
      setDrafts((all) => all.filter((d) => d.key !== row.key));
      setCurrent(savedKey(row.configuration.name));
      setError(null);
      return row.configuration.name;
    } catch (reason) {
      setError(errorText(reason));
      return null;
    } finally {
      setBusy(false);
    }
  };

  const remove = async (row: Draft) => {
    setDrafts((all) => all.filter((d) => d.key !== row.key));
    if (row.saved === null) return;
    try {
      applyListing(await call("run/delete", { name: row.saved }));
      setError(null);
    } catch (reason) {
      setError(errorText(reason));
    }
  };

  const runIt = async (row: Draft) => {
    const name = isDirty(row) ? await apply(row) : row.configuration.name;
    if (!name) return;
    select(name);
    closeConfigurations();
    await run(name);
  };

  return (
    <Modal
      open={editing.open}
      onOpenChange={(open) => !open && closeConfigurations()}
      title={t("run.dialog.title")}
      closeLabel={t("common.close")}
      size="xl"
      dismissible={false}
      footer={
        selected && (
          <>
            {error && (
              <p className="mr-auto self-center text-xs text-danger">{error}</p>
            )}
            <Button
              variant="ghost"
              disabled={busy}
              onClick={() => void remove(selected)}
            >
              {t("run.dialog.remove")}
            </Button>
            <Button
              disabled={busy || !isDirty(selected)}
              onClick={() => void apply(selected)}
            >
              {t("run.dialog.apply")}
            </Button>
            <Button
              variant="primary"
              disabled={busy}
              onClick={() => void runIt(selected)}
            >
              {t("run.dialog.run")}
            </Button>
          </>
        )
      }
    >
      <div className="flex h-[min(480px,calc(100vh-200px))] gap-4">
        <div className="flex w-56 shrink-0 flex-col rounded-control border border-border">
          <div className="flex h-8 shrink-0 items-center justify-between border-b border-border pr-1 pl-2.5">
            <span className="text-xs font-medium text-fg-muted">
              {t("run.dialog.list")}
            </span>
            <AddMenu
              label={t("run.dialog.add")}
              items={types.map((ty) => ({ id: ty.id, title: typeTitle(ty, ty.id) }))}
              onAdd={(id) => {
                const chosen = types.find((ty) => ty.id === id);
                if (chosen) add(chosen);
              }}
            />
          </div>
          <ul
            role="listbox"
            aria-label={t("run.dialog.list")}
            className="min-h-0 flex-1 overflow-auto p-1"
          >
            {rows.map((row) => (
              <li
                key={row.key}
                role="option"
                aria-selected={row === selected}
                tabIndex={0}
                onClick={() => setCurrent(row.key)}
                onKeyDown={(event) => {
                  if (event.key === "Enter") setCurrent(row.key);
                }}
                className={cn(
                  "flex h-7 cursor-default items-center gap-2 rounded-control px-2 text-[13px] outline-none focus-visible:ring-2 focus-visible:ring-ring",
                  row === selected
                    ? "bg-primary text-fg-on-primary"
                    : "text-fg hover:bg-hover",
                )}
              >
                <span className="min-w-0 flex-1 truncate">
                  {row.configuration.name}
                </span>
                {row.saved !== null && temporary.includes(row.saved) && (
                  <span className={cn("shrink-0 text-[11px]", row === selected ? "text-fg-on-primary" : "text-fg-muted")}>
                    {t("run.temporary")}
                  </span>
                )}
                {isDirty(row) && (
                  <span
                    aria-label={t("run.dialog.unsaved")}
                    className={cn(
                      "size-1.5 shrink-0 rounded-full",
                      row === selected ? "bg-fg-on-primary" : "bg-primary",
                    )}
                  />
                )}
              </li>
            ))}
          </ul>
          {problems.length > 0 && (
            <div
              className="flex shrink-0 items-start gap-1.5 border-t border-border p-2 text-xs text-warning"
              title={problems
                .map((p) => `${p.file}: ${errorMessage(p.error)}`)
                .join("\n")}
            >
              <TriangleAlert size={13} className="mt-0.5 shrink-0" />
              {t("run.dialog.problems")}
            </div>
          )}
        </div>
        <div className="min-w-0 flex-1 overflow-auto pr-1">
          {!selected ? (
            <p className="pt-6 text-center text-[13px] text-fg-muted">
              {t("run.dialog.empty")}
            </p>
          ) : (
            <div key={selected.key}>
              <div className="grid grid-cols-[10rem_1fr] items-center gap-3 py-1.5">
                <label className="text-[13px] text-fg">
                  {t("run.dialog.name")}
                </label>
                <Input
                  value={selected.configuration.name}
                  onValueChange={(name) =>
                    update(selected, (c) => ({ ...c, name }))
                  }
                  className="w-full"
                />
              </div>
              <div className="grid grid-cols-[10rem_1fr] items-center gap-3 py-1.5">
                <span className="text-[13px] text-fg">
                  {t("run.dialog.type")}
                </span>
                <span className="flex items-center gap-2 text-[13px] text-fg-muted">
                  {typeTitle(type, selected.configuration.type)}
                  {isDirty(selected) && (
                    <Badge tone="neutral">{t("run.dialog.unsaved")}</Badge>
                  )}
                </span>
              </div>
              {type?.description && (
                <p className="pb-2 pl-[calc(10rem+0.75rem)] text-xs text-fg-muted">
                  {pluginText(type.plugin, type.description)}
                </p>
              )}
              {selected.configuration.type !== GROUP_TYPE && (
                <TargetField
                  value={selected.configuration.target}
                  onChange={(target) =>
                    update(selected, ({ target: _before, ...c }) => (target ? { ...c, target } : c))
                  }
                />
              )}
              <div className="mt-1 border-t border-border pt-2">
                {type &&
                  fieldsOf(type.schema as Schema).map((field) => (
                    <SchemaField
                      key={field.key}
                      plugin={type.schemaPlugin}
                      sources={sourcesOf(selected.configuration)}
                      field={field}
                      value={selected.configuration.options[field.key]}
                      options={selected.configuration.options}
                      onChange={(value) =>
                        update(selected, (c) => ({
                          ...c,
                          options: { ...c.options, [field.key]: value },
                        }))
                      }
                    />
                  ))}
              </div>
              {/* A group starts others, which have their own. */}
              {selected.configuration.type !== GROUP_TYPE && (
                <div className="mt-1 border-t border-border pt-2">
                  <OrderedNames
                    title={t("run.dialog.envFiles")}
                    hint={t("run.dialog.envFilesHint")}
                    add={t("run.dialog.envFilesAdd")}
                    names={selected.configuration.envFiles ?? []}
                    offered={envFiles}
                    action={
                      <IconButton label={t("form.chooseFile")} icon={<FolderOpen size={15} />} onClick={() => void browseEnvFile(selected)} />
                    }
                    onChange={(names) => set(selected, "envFiles", names)}
                  />
                  <OrderedNames
                    title={t("run.dialog.before")}
                    hint={t("run.dialog.beforeHint")}
                    add={t("run.dialog.beforeAdd")}
                    names={selected.configuration.before ?? []}
                    offered={configurations.filter((c) => !temporary.includes(c.name) && c.name !== selected.saved).map((c) => c.name)}
                    onChange={(names) => set(selected, "before", names)}
                  />
                </div>
              )}
            </div>
          )}
        </div>
      </div>
    </Modal>
  );
}
