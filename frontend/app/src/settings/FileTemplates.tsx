// Kinds of new files: those a plugin comes with, as the user changed them, and the user's own;
// and the one chosen to edit. The value holds only what the user did (see withFileTemplate). A
// title of the plugin's is a message of it, and stays one while it is not changed.

import { Button, IconButton, Input, Textarea, cn } from "@devforge/ui";
import { Minus, Plus } from "lucide-react";
import { useRef, useState } from "react";
import { useTranslation } from "react-i18next";

import { hasPluginText, pluginText } from "../i18n.ts";
import { fileTemplateProblem, fileTemplatesIn, withFileTemplate, type OwnFileTemplate } from "./schema.ts";

const EMPTY: OwnFileTemplate = { title: "", file: "", body: "" };

export function FileTemplates({ plugin, label, builtIn, value, disabled, onChange }: { plugin: string; label: string; builtIn: OwnFileTemplate[]; value: unknown; disabled: boolean; onChange: (value: unknown) => void }) {
  const { t } = useTranslation();
  const titleOf = (title: string) => (hasPluginText(plugin, title) ? pluginText(plugin, title) : title);
  const kept = fileTemplatesIn(builtIn, value);
  const templates = kept.map((template) => ({ ...template, title: titleOf(template.title) }));
  // The template edited; one past the last is a new one.
  const [chosen, setChosen] = useState(0);
  const [draft, setDraft] = useState(() => templates[0] ?? EMPTY);

  const choose = (index: number, among = templates) => {
    setChosen(index);
    setDraft(among[index] ?? EMPTY);
  };
  const edited = { title: draft.title.trim(), file: draft.file.trim(), body: draft.body };
  const saved = templates[chosen] ?? EMPTY;
  const untouched = edited.title === saved.title && edited.file === saved.file && edited.body === saved.body;
  const problem = untouched ? null : fileTemplateProblem(edited);
  // With nothing changed the setting is as it came.
  const keep = (next: unknown[]) => onChange(next.length > 0 ? next : null);
  const save = () => {
    const before = kept[chosen]?.title;
    const next = before !== undefined && titleOf(before) === edited.title ? { ...edited, title: before } : edited;
    setDraft(edited);
    keep(withFileTemplate(builtIn, value, chosen, next));
  };
  const remove = () => {
    const others = templates.filter((_, index) => index !== chosen);
    choose(Math.max(0, chosen - 1), others);
    keep(withFileTemplate(builtIn, value, chosen, null));
  };
  // Going to its first field also shows that a new one is begun, and brings it into view.
  const first = useRef<HTMLInputElement>(null);
  const add = () => {
    choose(templates.length);
    first.current?.focus();
  };
  const field = (key: keyof OwnFileTemplate) => ({ disabled, value: draft[key], onValueChange: (text: string) => setDraft((now) => ({ ...now, [key]: text })) });

  return (
    <div className="flex w-[26rem] flex-col gap-2">
      <div className="flex gap-1">
        <ul role="listbox" aria-label={label} className="h-28 min-w-0 flex-1 overflow-auto rounded-control border border-border p-1">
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
          <IconButton size="sm" label={t("settings.templates.addFile")} icon={<Plus size={13} />} disabled={disabled} onClick={add} />
          <IconButton size="sm" label={t("settings.templates.removeFile")} icon={<Minus size={13} />} disabled={disabled || chosen >= templates.length} onClick={remove} />
        </div>
      </div>
      <div className="flex gap-2">
        <Input size="sm" aria-label={t("settings.templates.fileTitle")} placeholder={t("settings.templates.fileTitle")} ref={first} {...field("title")} />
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
