// The user's own live templates: the list of them, and the one chosen to edit. The value is
// `[{abbreviation, description, body, extensions}]`.

import { Button, IconButton, Input, Textarea, cn } from "@devforge/ui";
import { Minus, Plus } from "lucide-react";
import { useRef, useState } from "react";
import { useTranslation } from "react-i18next";

import { extensionsOf, templateProblem, templatesOf, type CustomTemplate } from "./schema.ts";

interface Draft {
  abbreviation: string;
  extensions: string;
  description: string;
  body: string;
}

const EMPTY: Draft = { abbreviation: "", extensions: "", description: "", body: "" };

function draftOf(template: CustomTemplate | undefined): Draft {
  if (!template) return EMPTY;
  return { abbreviation: template.abbreviation, extensions: template.extensions.join(", "), description: template.description ?? "", body: template.body };
}

export function LiveTemplates({ value, disabled, onChange }: { value: unknown; disabled: boolean; onChange: (value: unknown) => void }) {
  const { t } = useTranslation();
  const templates = templatesOf(value);
  // The template edited; one past the last is a new one.
  const [chosen, setChosen] = useState(0);
  const [draft, setDraft] = useState(() => draftOf(templates[0]));

  const choose = (index: number, among = templates) => {
    setChosen(index);
    setDraft(draftOf(among[index]));
  };
  const edited: CustomTemplate = {
    abbreviation: draft.abbreviation.trim(),
    description: draft.description.trim(),
    body: draft.body,
    extensions: extensionsOf(draft.extensions),
  };
  const untouched = JSON.stringify(draft) === JSON.stringify(draftOf(templates[chosen]));
  const problem = untouched ? null : templateProblem(edited, templates.filter((_, index) => index !== chosen));
  const save = () => {
    const next = [...templates];
    next[chosen] = edited;
    setDraft(draftOf(edited));
    onChange(next);
  };
  const remove = () => {
    const next = templates.filter((_, index) => index !== chosen);
    choose(Math.max(0, chosen - 1), next);
    onChange(next);
  };
  // Going to its first field also shows that a new one is begun, and brings it into view.
  const first = useRef<HTMLInputElement>(null);
  const add = () => {
    choose(templates.length);
    first.current?.focus();
  };
  const field = (key: keyof Draft) => ({ disabled, value: draft[key], onValueChange: (text: string) => setDraft((now) => ({ ...now, [key]: text })) });

  return (
    <div className="flex w-[26rem] flex-col gap-2">
      <div className="flex gap-1">
        <ul role="listbox" aria-label={t("settings.templates.custom")} className="h-28 min-w-0 flex-1 overflow-auto rounded-control border border-border p-1">
          {templates.map((template, index) => (
            <li
              key={index}
              role="option"
              aria-selected={index === chosen}
              onClick={() => choose(index)}
              className={cn("flex h-6 cursor-default items-center gap-2 rounded-control px-2 text-xs text-fg", index === chosen && "bg-primary-soft")}
            >
              <span className="shrink-0 font-mono">{template.abbreviation}</span>
              <span className="truncate text-fg-muted">{template.description}</span>
            </li>
          ))}
        </ul>
        <div className="flex flex-col gap-1">
          <IconButton size="sm" label={t("settings.templates.add")} icon={<Plus size={13} />} disabled={disabled} onClick={add} />
          <IconButton size="sm" label={t("settings.templates.remove")} icon={<Minus size={13} />} disabled={disabled || chosen >= templates.length} onClick={remove} />
        </div>
      </div>
      <div className="flex gap-2">
        <Input size="sm" aria-label={t("settings.templates.abbreviation")} placeholder={t("settings.templates.abbreviation")} ref={first} {...field("abbreviation")} />
        <Input size="sm" aria-label={t("settings.templates.extensions")} placeholder={t("settings.templates.extensions")} {...field("extensions")} />
      </div>
      <Input size="sm" aria-label={t("settings.templates.description")} placeholder={t("settings.templates.description")} {...field("description")} />
      <Textarea mono rows={6} aria-label={t("settings.templates.body")} placeholder={t("settings.templates.body")} {...field("body")} />
      <div className="flex h-control-sm items-center justify-between gap-2">
        <span role="status" className="min-w-0 truncate text-xs text-warning">
          {problem && t(`settings.templates.problem.${problem}`)}
        </span>
        <Button size="sm" variant="primary" disabled={disabled || untouched || problem !== null} onClick={save}>
          {t("settings.templates.save")}
        </Button>
      </div>
    </div>
  );
}
