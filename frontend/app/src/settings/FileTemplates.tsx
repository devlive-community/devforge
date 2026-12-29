// The user's own kinds of new files: the list of them, and the one chosen to edit. The value is
// `[{title, file, body}]`.

import { Button, IconButton, Input, Textarea, cn } from "@devforge/ui";
import { Minus, Plus } from "lucide-react";
import { useState } from "react";
import { useTranslation } from "react-i18next";

import { fileTemplateProblem, fileTemplatesOf, type OwnFileTemplate } from "./schema.ts";

const EMPTY: OwnFileTemplate = { title: "", file: "", body: "" };

export function FileTemplates({ value, disabled, onChange }: { value: unknown; disabled: boolean; onChange: (value: unknown) => void }) {
  const { t } = useTranslation();
  const templates = fileTemplatesOf(value);
  // The template edited; one past the last is a new one.
  const [chosen, setChosen] = useState(0);
  const [draft, setDraft] = useState(() => templates[0] ?? EMPTY);

  const choose = (index: number, among = templates) => {
    setChosen(index);
    setDraft(among[index] ?? EMPTY);
  };
  const edited = { title: draft.title.trim(), file: draft.file.trim(), body: draft.body };
  const untouched = JSON.stringify(edited) === JSON.stringify(templates[chosen] ?? EMPTY);
  const problem = untouched ? null : fileTemplateProblem(edited);
  const save = () => {
    const next = [...templates];
    next[chosen] = edited;
    setDraft(edited);
    onChange(next);
  };
  const remove = () => {
    const next = templates.filter((_, index) => index !== chosen);
    choose(Math.max(0, chosen - 1), next);
    onChange(next);
  };
  const field = (key: keyof OwnFileTemplate) => ({ disabled, value: draft[key], onValueChange: (text: string) => setDraft((now) => ({ ...now, [key]: text })) });

  return (
    <div className="flex w-[26rem] flex-col gap-2">
      <div className="flex gap-1">
        <ul role="listbox" aria-label={t("settings.templates.files")} className="h-28 min-w-0 flex-1 overflow-auto rounded-control border border-border p-1">
          {templates.map((template, index) => (
            <li
              key={index}
              role="option"
              aria-selected={index === chosen}
              onClick={() => choose(index)}
              className={cn("flex h-6 cursor-default items-center gap-2 rounded-control px-2 text-xs text-fg", index === chosen && "bg-primary-soft")}
            >
              <span className="shrink-0">{template.title}</span>
              <span className="truncate font-mono text-fg-muted">{template.file}</span>
            </li>
          ))}
        </ul>
        <div className="flex flex-col gap-1">
          <IconButton size="sm" label={t("settings.templates.addFile")} icon={<Plus size={13} />} disabled={disabled} onClick={() => choose(templates.length)} />
          <IconButton size="sm" label={t("settings.templates.removeFile")} icon={<Minus size={13} />} disabled={disabled || chosen >= templates.length} onClick={remove} />
        </div>
      </div>
      <div className="flex gap-2">
        <Input size="sm" aria-label={t("settings.templates.fileTitle")} placeholder={t("settings.templates.fileTitle")} {...field("title")} />
        <Input size="sm" aria-label={t("settings.templates.fileName")} placeholder={t("settings.templates.fileName")} {...field("file")} />
      </div>
      <Textarea mono rows={6} aria-label={t("settings.templates.fileBody")} placeholder={t("settings.templates.fileBody")} {...field("body")} />
      <div className="flex h-control-sm items-center justify-between gap-2">
        <span role="status" className="min-w-0 truncate text-xs text-warning">
          {problem && t(`settings.templates.fileProblem.${problem}`)}
        </span>
        <Button size="sm" variant="primary" disabled={disabled || untouched || problem !== null} onClick={save}>
          {t("settings.templates.saveFile")}
        </Button>
      </div>
    </div>
  );
}
