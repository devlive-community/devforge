// The New Project dialog: the generators plugins offer on the left, the chosen one's form on
// the right (drawn from its schema, below the name and folder every project has). Creating
// makes the project in a new folder and opens it (crates/app/devforge-desktop/src/new_projects.rs).

import { Button, Empty, IconButton, Input, Modal, cn } from "@devforge/ui";
import { RequestFailed } from "@devforge/protocol";
import { FolderOpen, PackagePlus } from "lucide-react";
import { useEffect, useMemo, useState } from "react";
import { useTranslation } from "react-i18next";

import { core } from "../dfp.ts";
import { errorText, pluginErrorMessage } from "../errors.ts";
import { loadNamespaces, pluginText } from "../i18n.ts";
import type { Schema } from "../settings/schema.ts";
import { defaultsOf, fieldsOf } from "../forms/fields.ts";
import { SchemaField, type Choice, type FieldSources } from "../forms/SchemaField.tsx";
import { projectName } from "./projectName.ts";
import { openProject } from "./recent.ts";

interface Generator {
  id: string;
  plugin: string;
  title: string;
  description: string | null;
  schema: Schema;
  /** The field whose last part names the project. */
  nameFrom: string | null;
}

async function call<T>(method: string, params: unknown = null): Promise<T> {
  const client = await core();
  if (!client) throw new Error("no core");
  return client.request<T>(method, params);
}

/** `location` and `name` joined with the separator `location` uses. */
function joined(location: string, name: string): string {
  const separator = location.includes("\\") && !location.includes("/") ? "\\" : "/";
  return location.endsWith(separator) ? `${location}${name}` : `${location}${separator}${name}`;
}

export function NewProjectDialog({ open, onOpenChange }: { open: boolean; onOpenChange: (open: boolean) => void }) {
  const { t } = useTranslation();
  const [generators, setGenerators] = useState<Generator[] | null>(null);
  const [chosen, setChosen] = useState<string | null>(null);
  // What the user typed; until then the generator may name the project.
  const [typedName, setName] = useState<string | null>(null);
  const [location, setLocation] = useState("");
  const [options, setOptions] = useState<Record<string, Record<string, unknown>>>({});
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    if (!open) return;
    let live = true;
    setError(null);
    void (async () => {
      try {
        const listed = await call<{ generators: Generator[]; location: string | null }>("newProject/generators");
        const client = await core();
        if (client) await loadNamespaces(client, listed.generators.map((g) => g.plugin));
        if (!live) return;
        setGenerators(listed.generators);
        setChosen((current) => current ?? (listed.generators.find((g) => !g.nameFrom) ?? listed.generators[0])?.id ?? null);
        setLocation((current) => current || listed.location || "");
      } catch (reason) {
        if (live) {
          setGenerators([]);
          setError(errorText(reason));
        }
      }
    })();
    return () => {
      live = false;
    };
  }, [open]);

  const generator = generators?.find((g) => g.id === chosen);
  const values = useMemo(
    () => (generator ? (options[generator.id] ?? defaultsOf(generator.schema)) : {}),
    [generator, options],
  );
  const sources: FieldSources | null = useMemo(
    () =>
      generator
        ? {
            choices: async (key, current) =>
              (await call<Choice[]>("newProject/choices", { generator: generator.id, key, options: current })) ?? [],
            pick: async () => (await call<string | null>("newProject/pickLocation")) ?? null,
          }
        : null,
    [generator],
  );

  const name = typedName ?? (generator?.nameFrom ? projectName(String(values[generator.nameFrom] ?? "")) : "demo");
  const missing =
    !generator ||
    !name.trim() ||
    !location.trim() ||
    fieldsOf(generator.schema).some((f) => {
      const value = values[f.key];
      return f.required && (value === undefined || value === null || (typeof value === "string" && !value.trim()));
    });

  const browse = async () => {
    try {
      const picked = await call<string | null>("newProject/pickLocation");
      if (picked) setLocation(picked);
    } catch (reason) {
      setError(errorText(reason));
    }
  };

  const create = async () => {
    if (!generator || missing) return;
    setBusy(true);
    setError(null);
    try {
      const made = await call<{ path: string }>("newProject/create", {
        generator: generator.id,
        location: location.trim(),
        name: name.trim(),
        options: values,
      });
      onOpenChange(false);
      await openProject(made.path);
    } catch (reason) {
      setError(reason instanceof RequestFailed ? pluginErrorMessage(generator.plugin, reason.error) : errorText(reason));
    } finally {
      setBusy(false);
    }
  };

  let body;
  if (generators === null) {
    body = null;
  } else if (generators.length === 0) {
    body = (
      <Empty
        icon={<PackagePlus size={32} strokeWidth={1.5} />}
        title={t("newProject.none")}
        description={error ?? t("newProject.noneHint")}
      />
    );
  } else {
    body = (
      <div className="flex h-[min(520px,calc(100vh-200px))] gap-4">
        <ul
          role="listbox"
          aria-label={t("newProject.generators")}
          className="w-52 shrink-0 overflow-auto rounded-control border border-border p-1"
        >
          {generators.map((g) => (
            <li
              key={g.id}
              role="option"
              aria-selected={g.id === chosen}
              tabIndex={0}
              onClick={() => setChosen(g.id)}
              onKeyDown={(event) => {
                if (event.key === "Enter") setChosen(g.id);
              }}
              className={cn(
                "flex h-8 cursor-default items-center rounded-control px-2 text-[13px] outline-none focus-visible:ring-2 focus-visible:ring-ring",
                g.id === chosen ? "bg-primary text-fg-on-primary" : "text-fg hover:bg-hover",
              )}
            >
              <span className="truncate">{pluginText(g.plugin, g.title)}</span>
            </li>
          ))}
        </ul>
        {generator && sources && (
          <div className="min-w-0 flex-1 overflow-auto pr-1">
            {generator.description && (
              <p className="pb-2 text-xs text-fg-muted">{pluginText(generator.plugin, generator.description)}</p>
            )}
            <div className="grid grid-cols-[10rem_1fr] items-start gap-3 py-1.5">
              <label htmlFor="new-project-name" className="pt-1.5 text-[13px] text-fg">
                {t("newProject.name")}
                <span className="text-danger"> *</span>
              </label>
              <Input id="new-project-name" value={name} onValueChange={setName} invalid={!name.trim()} className="w-full" />
            </div>
            <div className="grid grid-cols-[10rem_1fr] items-start gap-3 py-1.5">
              <label htmlFor="new-project-location" className="pt-1.5 text-[13px] text-fg">
                {t("newProject.location")}
                <span className="text-danger"> *</span>
              </label>
              <div className="min-w-0">
                <div className="flex items-center gap-2">
                  <Input
                    id="new-project-location"
                    value={location}
                    onValueChange={setLocation}
                    invalid={!location.trim()}
                    className="w-full"
                  />
                  <IconButton label={t("newProject.chooseLocation")} icon={<FolderOpen size={15} />} onClick={() => void browse()} />
                </div>
                {location.trim() && name.trim() && (
                  <p className="mt-1 truncate text-xs text-fg-muted">
                    {t("newProject.locationHint", { path: joined(location.trim(), name.trim()) })}
                  </p>
                )}
              </div>
            </div>
            <div className="mt-1 border-t border-border pt-2">
              {fieldsOf(generator.schema).map((field) => (
                <SchemaField
                  key={`${generator.id}:${field.key}`}
                  plugin={generator.plugin}
                  field={field}
                  value={values[field.key]}
                  options={values}
                  sources={sources}
                  onChange={(value) => setOptions((all) => ({ ...all, [generator.id]: { ...values, [field.key]: value } }))}
                />
              ))}
            </div>
          </div>
        )}
      </div>
    );
  }

  return (
    <Modal
      open={open}
      onOpenChange={onOpenChange}
      title={t("newProject.title")}
      closeLabel={t("common.close")}
      size="xl"
      dismissible={false}
      busy={busy}
      footer={
        generators && generators.length > 0 ? (
          <>
            {error && <p className="mr-auto self-center text-xs text-danger">{error}</p>}
            <Button variant="primary" loading={busy} disabled={missing} onClick={() => void create()}>
              {busy ? t("newProject.creating") : t("newProject.create")}
            </Button>
          </>
        ) : undefined
      }
    >
      {body}
    </Modal>
  );
}
