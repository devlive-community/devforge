// One field of a form drawn from a JSON Schema a plugin declares (run configurations, new
// projects): a switch, a list of values, a text the plugin offers choices for, a path picked
// with the system's dialog… Where choices and paths come from is the form's business.

import {
  Button,
  Checkbox,
  Combobox,
  IconButton,
  Input,
  Select,
  Switch,
  Textarea,
  toast,
  type ComboboxOption,
} from "@devforge/ui";
import { FolderOpen, Search } from "lucide-react";
import { useEffect, useId, useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";

import { Loading } from "../chrome/Loading.tsx";
import { errorText } from "../errors.ts";
import { pluginText } from "../i18n.ts";
import { controlFor, parseText, textOf, type Control } from "../settings/schema.ts";
import type { Field } from "./fields.ts";
import { groupChoices, type Choice } from "./fields.ts";

export type { Choice } from "./fields.ts";

/** Where a form's fields get what the plugin offers. */
export interface FieldSources {
  /** The choices of field `key`, given what the form holds. */
  choices: (key: string, options: Record<string, unknown>) => Promise<Choice[]>;
  /** A path the user picks; `null` when they cancel. */
  pick: (kind: "directory" | "file") => Promise<string | null>;
}

function FieldInput({
  field,
  control,
  value,
  onChange,
}: {
  field: Field;
  control: Control;
  value: unknown;
  onChange: (value: unknown) => void;
}) {
  const [text, setText] = useState(textOf(control, value));
  const [bad, setBad] = useState(false);
  useEffect(() => setText(textOf(control, value)), [control, value]);
  const change = (next: string) => {
    setText(next);
    const parsed = parseText(control, next);
    setBad(parsed === undefined);
    if (parsed !== undefined) onChange(control.kind === "text" && next === "" && !field.required ? "" : parsed);
  };
  if (control.kind === "list" || control.kind === "json") {
    return (
      <Textarea
        mono
        rows={control.kind === "list" ? 3 : 5}
        value={text}
        onValueChange={change}
        invalid={bad}
        className="w-full"
      />
    );
  }
  return (
    <Input value={text} onValueChange={change} invalid={bad} className={control.kind === "number" ? "w-28" : "w-full"} />
  );
}

/** Loads the choices of `field` when asked, dropping answers that came too late; `choices` is
 *  `null` until there are any, `failure` why the last try gave none. */
function useChoices(field: Field, options: Record<string, unknown>, sources: FieldSources) {
  const [choices, setChoices] = useState<Choice[] | null>(null);
  const [failure, setFailure] = useState<string | null>(null);
  const [loading, setLoading] = useState(false);
  const asked = useRef(0);
  const load = async () => {
    const ask = ++asked.current;
    setLoading(true);
    try {
      const found = await sources.choices(field.key, options);
      if (ask !== asked.current) return;
      setChoices(found ?? []);
      setFailure(null);
    } catch (reason) {
      if (ask === asked.current) setFailure(errorText(reason));
    } finally {
      if (ask === asked.current) setLoading(false);
    }
  };
  return { choices, failure, loading, load };
}

/** A field whose choices the plugin gives: typed, or picked from the list it loads. */
function ChoiceInput({
  field,
  value,
  options,
  sources,
  onChange,
}: {
  field: Field;
  value: unknown;
  options: Record<string, unknown>;
  sources: FieldSources;
  onChange: (value: unknown) => void;
}) {
  const { t } = useTranslation();
  const { choices, failure, loading, load } = useChoices(field, options, sources);
  useEffect(() => {
    if (failure) toast({ title: failure, tone: "danger" });
  }, [failure]);
  const shown: ComboboxOption[] = (choices ?? []).map((c) => ({ value: c.value, label: c.label ?? undefined, detail: c.detail ?? undefined }));
  return (
    <Combobox
      value={typeof value === "string" ? value : ""}
      onValueChange={onChange}
      options={shown}
      loading={loading}
      emptyText={t("form.noChoices")}
      invalid={field.required && !(typeof value === "string" && value.trim())}
      onOpenChange={(open) => {
        if (open) void load();
      }}
    />
  );
}

/** A list field whose choices the plugin gives: several are checked, by group, filtered. */
function MultiChoiceInput({
  field,
  value,
  options,
  sources,
  onChange,
}: {
  field: Field;
  value: unknown;
  options: Record<string, unknown>;
  sources: FieldSources;
  onChange: (value: unknown) => void;
}) {
  const { t } = useTranslation();
  const { choices, failure, loading, load } = useChoices(field, options, sources);
  const [query, setQuery] = useState("");
  const picked = useMemo(
    () => (Array.isArray(value) ? value.filter((v): v is string => typeof v === "string") : []),
    [value],
  );
  // Loaded once when shown, and again when the fields it depends on change.
  const depends = JSON.stringify(options);
  useEffect(() => {
    void load();
  }, [depends]);
  const groups = useMemo(() => groupChoices(choices ?? [], query), [choices, query]);
  const toggle = (choice: string, on: boolean) =>
    onChange(on ? [...picked.filter((p) => p !== choice), choice] : picked.filter((p) => p !== choice));
  const labelOf = (v: string) => choices?.find((c) => c.value === v)?.label ?? v;
  return (
    <div className="flex flex-col gap-1.5">
      <div className="flex items-center gap-2">
        <Input
          type="search"
          value={query}
          onValueChange={setQuery}
          placeholder={t("form.filter")}
          aria-label={t("form.filter")}
          leading={<Search size={14} />}
          className="w-full"
        />
      </div>
      {picked.length > 0 && (
        <p className="text-xs text-fg-muted">{t("form.picked", { count: picked.length, names: picked.map(labelOf).join(", ") })}</p>
      )}
      <div className="h-52 overflow-auto rounded-control border border-border px-2 py-1">
        {choices === null && failure !== null && !loading ? (
          <div role="alert" className="flex h-full flex-col items-center justify-center gap-2 px-4 text-center text-xs text-danger">
            {failure}
            <Button size="sm" onClick={() => void load()}>
              {t("view.retry")}
            </Button>
          </div>
        ) : choices === null ? (
          <div className="flex h-full items-center justify-center">
            <Loading>{t("form.loading")}</Loading>
          </div>
        ) : groups.length === 0 ? (
          <p className="py-2 text-xs text-fg-muted">{t("form.noChoices")}</p>
        ) : (
          groups.map((group) => (
            <div key={group.name ?? ""} className="py-1">
              {group.name && <p className="pb-0.5 text-xs font-medium text-fg-muted">{group.name}</p>}
              {group.choices.map((choice) => (
                <Checkbox
                  key={choice.value}
                  checked={picked.includes(choice.value)}
                  onCheckedChange={(on) => toggle(choice.value, on)}
                  label={choice.label ?? choice.value}
                  description={choice.detail ?? undefined}
                  className="py-0.5"
                />
              ))}
            </div>
          ))
        )}
      </div>
    </div>
  );
}

/** A path field: typed, or picked with the system's dialog. */
function PathInput({
  field,
  kind,
  value,
  sources,
  onChange,
}: {
  field: Field;
  kind: "directory" | "file";
  value: unknown;
  sources: FieldSources;
  onChange: (value: unknown) => void;
}) {
  const { t } = useTranslation();
  const text = typeof value === "string" ? value : "";
  const browse = async () => {
    try {
      const picked = await sources.pick(kind);
      if (picked !== null && picked !== undefined) onChange(picked);
    } catch (reason) {
      toast({ title: errorText(reason), tone: "danger" });
    }
  };
  return (
    <div className="flex items-center gap-2">
      <Input value={text} onValueChange={(next) => onChange(next)} invalid={field.required && !text.trim()} className="w-full" />
      <IconButton
        label={t(kind === "directory" ? "form.chooseFolder" : "form.chooseFile")}
        icon={<FolderOpen size={15} />}
        onClick={() => void browse()}
      />
    </div>
  );
}

/** A labelled field of a schema form, its texts the messages of `plugin`. */
export function SchemaField({
  plugin,
  field,
  value,
  options,
  sources,
  onChange,
}: {
  plugin: string;
  field: Field;
  value: unknown;
  options: Record<string, unknown>;
  sources: FieldSources;
  onChange: (value: unknown) => void;
}) {
  const label = useId();
  const control = useMemo(() => controlFor(field.schema), [field.schema]);
  const choices = control.kind === "text" || control.kind === "list" ? field.schema["x-choices"] : undefined;
  const title = typeof field.schema.title === "string" ? pluginText(plugin, field.schema.title) : field.key;
  const hint = typeof field.schema.description === "string" ? pluginText(plugin, field.schema.description) : null;
  let input;
  if (control.kind === "switch") {
    input = <Switch checked={value === true} onCheckedChange={onChange} />;
  } else if (control.kind === "select") {
    input = (
      <Select
        value={typeof value === "string" ? value : null}
        onValueChange={onChange}
        options={control.options.map((o) => ({
          value: o.value,
          label: o.title ? pluginText(plugin, o.title) : o.value,
        }))}
        className="w-56"
      />
    );
  } else if (choices === "provider" && control.kind === "list") {
    input = <MultiChoiceInput field={field} value={value} options={options} sources={sources} onChange={onChange} />;
  } else if (choices === "provider") {
    input = <ChoiceInput field={field} value={value} options={options} sources={sources} onChange={onChange} />;
  } else if (control.kind === "text" && (choices === "directory" || choices === "file")) {
    input = <PathInput field={field} kind={choices} value={value} sources={sources} onChange={onChange} />;
  } else {
    input = <FieldInput field={field} control={control} value={value} onChange={onChange} />;
  }
  return (
    <div role="group" aria-labelledby={label} className="grid grid-cols-[10rem_1fr] items-start gap-3 py-1.5">
      <span id={label} className="pt-1.5 text-[13px] text-fg">
        {title}
        {field.required && <span className="text-danger"> *</span>}
      </span>
      <div className="min-w-0">
        {input}
        {hint && <p className="mt-1 text-xs text-fg-muted">{hint}</p>}
      </div>
    </div>
  );
}
