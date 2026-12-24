// Where the project's programs can run: the choice in a run configuration's form, and the dialog
// that sets the targets up. Nothing of it shows until a plugin brings a type of target.

import { Button, Input, Modal, Select, cn } from "@devforge/ui";
import { useState } from "react";
import { useTranslation } from "react-i18next";

import { errorText } from "../errors.ts";
import { defaultsOf, fieldsOf, uniqueName } from "../forms/fields.ts";
import { SchemaField, type FieldSources } from "../forms/SchemaField.tsx";
import { pluginText } from "../i18n.ts";
import type { Schema } from "../settings/schema.ts";
import { AddMenu } from "./AddMenu.tsx";
import { call, loadConfigurations, useRun, type Target } from "./store.ts";

export function TargetField({ value, onChange }: { value: string | undefined; onChange: (target: string | null) => void }) {
  const { t } = useTranslation();
  const targets = useRun((state) => state.targets);
  const types = useRun((state) => state.targetTypes);
  const [managing, setManaging] = useState(false);
  if (types.length === 0 && !value) return null;
  const options = [
    { value: "", label: t("run.target.here") },
    ...targets.map((target) => ({ value: target.name, label: target.name })),
    ...(value && !targets.some((target) => target.name === value) ? [{ value, label: t("run.target.gone", { name: value }) }] : []),
  ];
  return (
    <div className="grid grid-cols-[10rem_1fr] items-center gap-3 py-1.5">
      <span className="text-[13px] text-fg">{t("run.target.field")}</span>
      <div className="flex items-center gap-2">
        <div className="min-w-0 flex-1">
          <Select aria-label={t("run.target.field")} value={value ?? ""} options={options} onValueChange={(name) => onChange(name || null)} />
        </div>
        <Button size="sm" onClick={() => setManaging(true)}>
          {t("run.target.manage")}
        </Button>
      </div>
      {managing && (
        <TargetsDialog
          start={value ?? null}
          onClose={() => setManaging(false)}
          onRenamed={(from, to) => from === value && onChange(to)}
        />
      )}
    </div>
  );
}

interface Draft {
  /** The name it is saved under; `null` for a new one. */
  saved: string | null;
  target: Target;
}

const NO_SOURCES: FieldSources = { choices: async () => [], pick: async (kind) => (await call<string | null>("run/pick", { kind })) ?? null };

function TargetsDialog({ start, onClose, onRenamed }: { start: string | null; onClose: () => void; onRenamed: (from: string, to: string) => void }) {
  const { t } = useTranslation();
  const targets = useRun((state) => state.targets);
  const types = useRun((state) => state.targetTypes);
  const [drafts, setDrafts] = useState<Draft[]>([]);
  const [current, setCurrent] = useState(start);
  const [message, setMessage] = useState<{ text: string; bad: boolean } | null>(null);
  const [busy, setBusy] = useState(false);

  const rows: Draft[] = [
    ...targets.map((target) => drafts.find((d) => d.saved === target.name) ?? { saved: target.name, target }),
    ...drafts.filter((d) => d.saved === null),
  ];
  // A new one has no name of its own yet that could not change: there is one at a time.
  const selected = rows.find((row) => row.saved === current) ?? rows[0];
  const type = types.find((ty) => ty.id === selected?.target.type);
  const dirty = (row: Draft) => drafts.includes(row);

  const choose = (saved: string | null) => {
    setCurrent(saved);
    setMessage(null);
  };
  const update = (row: Draft, target: Target) => {
    setDrafts((all) => [...all.filter((d) => d.saved !== row.saved), { ...row, target }]);
    setMessage(null);
  };
  const add = (id: string) => {
    const chosen = types.find((ty) => ty.id === id);
    if (!chosen) return;
    const name = uniqueName(pluginText(chosen.plugin, chosen.title), rows.filter((row) => row.saved !== null).map((row) => row.target.name));
    setDrafts((all) => [...all.filter((d) => d.saved !== null), { saved: null, target: { name, type: id, options: defaultsOf(chosen.schema as Schema) } }]);
    choose(null);
  };
  /** Does `act`, telling why when it fails. */
  const attempt = async (act: () => Promise<void>) => {
    setBusy(true);
    setMessage(null);
    try {
      await act();
    } catch (reason) {
      setMessage({ text: errorText(reason), bad: true });
    } finally {
      setBusy(false);
    }
  };
  const apply = (row: Draft) =>
    attempt(async () => {
      const listed = await call<{ targets: Target[] }>("run/saveTarget", { target: row.target, previous: row.saved });
      useRun.setState({ targets: listed.targets });
      setDrafts((all) => all.filter((d) => d.saved !== row.saved));
      setCurrent(row.target.name);
      if (row.saved !== null && row.saved !== row.target.name) {
        await loadConfigurations();
        onRenamed(row.saved, row.target.name);
      }
    });
  const remove = (row: Draft) =>
    attempt(async () => {
      if (row.saved !== null) {
        const listed = await call<{ targets: Target[] }>("run/deleteTarget", { name: row.saved });
        useRun.setState({ targets: listed.targets });
      }
      setDrafts((all) => all.filter((d) => d.saved !== row.saved));
    });
  const check = (row: Draft) =>
    attempt(async () => {
      const { about } = await call<{ about: string }>("run/checkTarget", { target: row.target });
      setMessage({ text: t("run.target.found", { about }), bad: false });
    });

  return (
    <Modal
      open
      onOpenChange={(open) => !open && onClose()}
      title={t("run.target.title")}
      closeLabel={t("common.close")}
      size="lg"
      dismissible={false}
      footer={
        selected && (
          <>
            <p role="status" title={message?.text} className={cn("mr-auto line-clamp-2 self-center text-xs", message?.bad ? "text-danger" : "text-success")}>
              {message?.text}
            </p>
            <Button variant="ghost" disabled={busy} onClick={() => void remove(selected)}>
              {t("run.target.remove")}
            </Button>
            <Button disabled={busy} loading={busy} onClick={() => void check(selected)}>
              {t("run.target.check")}
            </Button>
            <Button variant="primary" disabled={busy || !dirty(selected)} onClick={() => void apply(selected)}>
              {t("run.target.apply")}
            </Button>
          </>
        )
      }
    >
      <div className="flex h-[min(400px,calc(100vh-220px))] gap-4">
        <div className="flex w-44 shrink-0 flex-col rounded-control border border-border">
          <div className="flex h-8 shrink-0 items-center justify-between border-b border-border pr-1 pl-2.5">
            <span className="text-xs font-medium text-fg-muted">{t("run.target.list")}</span>
            <AddMenu label={t("run.target.add")} items={types.map((ty) => ({ id: ty.id, title: pluginText(ty.plugin, ty.title) }))} onAdd={add} />
          </div>
          <ul role="listbox" aria-label={t("run.target.list")} className="min-h-0 flex-1 overflow-auto p-1">
            {rows.map((row) => (
              <li
                key={row.saved ?? ""}
                role="option"
                aria-selected={row === selected}
                tabIndex={0}
                onClick={() => choose(row.saved)}
                onKeyDown={(event) => {
                  if (event.key === "Enter") choose(row.saved);
                }}
                className={cn(
                  "flex h-7 cursor-default items-center gap-2 rounded-control px-2 text-[13px] outline-none focus-visible:ring-2 focus-visible:ring-ring",
                  row === selected ? "bg-primary text-fg-on-primary" : "text-fg hover:bg-hover",
                )}
              >
                <span className="min-w-0 flex-1 truncate">{row.target.name}</span>
                {dirty(row) && <span aria-label={t("run.dialog.unsaved")} className={cn("size-1.5 shrink-0 rounded-full", row === selected ? "bg-fg-on-primary" : "bg-primary")} />}
              </li>
            ))}
          </ul>
        </div>
        <div className="min-w-0 flex-1 overflow-auto pr-1">
          {!selected ? (
            <p className="pt-6 text-center text-[13px] text-fg-muted">{t("run.target.empty")}</p>
          ) : (
            <div key={selected.saved ?? ""}>
              <div className="grid grid-cols-[10rem_1fr] items-center gap-3 py-1.5">
                <span className="text-[13px] text-fg">{t("run.dialog.name")}</span>
                <Input
                  aria-label={t("run.dialog.name")}
                  value={selected.target.name}
                  onValueChange={(name) => update(selected, { ...selected.target, name })}
                  className="w-full"
                />
              </div>
              <p className="pb-2 pl-[calc(10rem+0.75rem)] text-xs text-fg-muted">
                {type ? pluginText(type.plugin, type.description ?? type.title) : selected.target.type}
              </p>
              {type &&
                fieldsOf(type.schema as Schema).map((field) => (
                  <SchemaField
                    key={field.key}
                    plugin={type.plugin}
                    sources={NO_SOURCES}
                    field={field}
                    value={selected.target.options[field.key]}
                    options={selected.target.options}
                    onChange={(value) => update(selected, { ...selected.target, options: { ...selected.target.options, [field.key]: value } })}
                  />
                ))}
            </div>
          )}
        </div>
      </div>
    </Modal>
  );
}
