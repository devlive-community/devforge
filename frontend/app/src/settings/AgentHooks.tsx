// The user's commands that run while the agent works: the list of them, and the one chosen to
// edit. The value is `[{when, command, files}]`.

import { Button, IconButton, Input, Select, cn } from "@devforge/ui";
import { Minus, Plus } from "lucide-react";
import { useState } from "react";
import { useTranslation } from "react-i18next";

import { HOOK_TIMES, agentHooksOf, hookHasFiles, type AgentHook } from "./schema.ts";

const EMPTY: AgentHook = { when: "changed", command: "", files: "" };

export function AgentHooks({ value, disabled, onChange }: { value: unknown; disabled: boolean; onChange: (value: unknown) => void }) {
  const { t } = useTranslation();
  const hooks = agentHooksOf(value);
  // The one edited; one past the last is a new one.
  const [chosen, setChosen] = useState(0);
  const [draft, setDraft] = useState(hooks[0] ?? EMPTY);

  const choose = (index: number, among = hooks) => {
    setChosen(index);
    setDraft(among[index] ?? EMPTY);
  };
  const untouched = JSON.stringify(draft) === JSON.stringify(hooks[chosen] ?? EMPTY);
  const save = () => {
    const next = [...hooks];
    next[chosen] = { when: draft.when, command: draft.command.trim(), files: hookHasFiles(draft.when) ? draft.files.trim() : "", ...(draft.when === "before" ? { tools: draft.tools?.trim() ?? "" } : {}) };
    setDraft(next[chosen]);
    onChange(next);
  };
  const remove = () => {
    const next = hooks.filter((_, index) => index !== chosen);
    choose(Math.max(0, chosen - 1), next);
    onChange(next);
  };

  return (
    <div className="flex w-[26rem] flex-col gap-2">
      <div className="flex gap-1">
        <ul role="listbox" aria-label={t("settings.ai.hooks")} className="h-20 min-w-0 flex-1 overflow-auto rounded-control border border-border p-1">
          {hooks.map((hook, index) => (
            <li
              key={index}
              role="option"
              aria-selected={index === chosen}
              onClick={() => choose(index)}
              className={cn("flex h-6 cursor-default items-center gap-2 rounded-control px-2 text-xs text-fg", index === chosen && "bg-primary-soft")}
            >
              <span className="min-w-0 flex-1 truncate font-mono">{hook.command}</span>
              <span className="shrink-0 text-fg-muted">{t(`settings.ai.hook.${hook.when}`)}</span>
            </li>
          ))}
        </ul>
        <div className="flex flex-col gap-1">
          <IconButton size="sm" label={t("settings.ai.hook.add")} icon={<Plus size={13} />} disabled={disabled} onClick={() => choose(hooks.length)} />
          <IconButton size="sm" label={t("settings.ai.hook.remove")} icon={<Minus size={13} />} disabled={disabled || chosen >= hooks.length} onClick={remove} />
        </div>
      </div>
      <Input
        size="sm"
        disabled={disabled}
        aria-label={t("settings.ai.hook.command")}
        placeholder={t("settings.ai.hook.commandExample")}
        value={draft.command}
        onValueChange={(command) => setDraft((now) => ({ ...now, command }))}
      />
      <div className="flex gap-2">
        <Select
          size="sm"
          disabled={disabled}
          aria-label={t("settings.ai.hook.when")}
          value={draft.when}
          onValueChange={(when) => setDraft((now) => ({ ...now, when: when as AgentHook["when"] }))}
          options={HOOK_TIMES.map((when) => ({ value: when, label: t(`settings.ai.hook.${when}`) }))}
        />
        <Input
          size="sm"
          disabled={disabled || !hookHasFiles(draft.when)}
          aria-label={t("settings.ai.hook.files")}
          placeholder={hookHasFiles(draft.when) ? t("settings.ai.hook.filesExample") : ""}
          value={hookHasFiles(draft.when) ? draft.files : ""}
          onValueChange={(files) => setDraft((now) => ({ ...now, files }))}
        />
      </div>
      {/* Kept in its place, so nothing moves when another time is chosen. */}
      <div className="flex min-h-20 flex-col gap-1">
        {draft.when !== "before" ? null : <Input
          size="sm"
          disabled={disabled}
          aria-label={t("settings.ai.hook.tools")}
          placeholder={t("settings.ai.hook.toolsExample")}
          value={draft.tools ?? ""}
          onValueChange={(tools) => setDraft((now) => ({ ...now, tools }))}
        />}
        <p className="text-xs text-fg-muted">{t(`settings.ai.hook.${draft.when}Hint`)}</p>
      </div>
      <div className="flex justify-end">
        <Button size="sm" variant="primary" disabled={disabled || untouched || !draft.command.trim()} onClick={save}>
          {t("settings.templates.save")}
        </Button>
      </div>
    </div>
  );
}
