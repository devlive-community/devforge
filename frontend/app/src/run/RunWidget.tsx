// The title bar's run controls: the configuration to run, Run, Debug and Stop.

import { IconButton, Select } from "@devforge/ui";
import { Bug, Play, ShieldCheck, Square } from "lucide-react";
import { useTranslation } from "react-i18next";

import { startedBy } from "./group.ts";
import { isActive } from "./model.ts";
import { openConfigurations, run, select, startable, stop, useRun } from "./store.ts";

/** The value of the entry that opens the configurations dialog. */
const EDIT = "\u0000edit";

export function RunWidget() {
  const { t } = useTranslation();
  const configurations = useRun((state) => state.configurations);
  const selected = useRun((state) => state.selected);
  const executions = useRun((state) => state.executions);
  const names = selected === null ? [] : startedBy(selected, configurations);
  const running = executions.filter((e) => names.includes(e.name) && isActive(e));
  // Follows the types as they load.
  const canDebug = useRun((state) => (state.types.length > 0 ? startable(selected, "debug") : false));
  const canCover = useRun((state) => (state.types.length > 0 ? startable(selected, "coverage") : false));

  if (configurations.length === 0) {
    return (
      <button
        type="button"
        onClick={() => openConfigurations()}
        className="h-control-sm cursor-default rounded-control px-2 text-xs text-fg-muted outline-none hover:bg-hover hover:text-fg focus-visible:ring-2 focus-visible:ring-ring"
      >
        {t("run.widget.add")}
      </button>
    );
  }
  return (
    <div className="flex items-center gap-0.5">
      <Select
        size="sm"
        aria-label={t("run.widget.choose")}
        value={selected}
        onValueChange={(value: string) => (value === EDIT ? openConfigurations(selected) : select(value))}
        options={[
          ...configurations.map((c) => ({ value: c.name, label: c.name })),
          { value: EDIT, label: t("run.widget.edit") },
        ]}
        className="w-44"
      />
      <IconButton
        size="sm"
        label={t("run.widget.run", { name: selected ?? "" })}
        icon={<Play size={14} className="text-success" />}
        disabled={!selected}
        onClick={() => selected && void run(selected)}
      />
      {canDebug && (
        <IconButton
          size="sm"
          label={t("run.widget.debug", { name: selected ?? "" })}
          icon={<Bug size={14} className="text-success" />}
          disabled={!selected}
          onClick={() => selected && void run(selected, "debug")}
        />
      )}
      {canCover && (
        <IconButton
          size="sm"
          label={t("run.widget.coverage", { name: selected ?? "" })}
          icon={<ShieldCheck size={14} className="text-success" />}
          disabled={!selected}
          onClick={() => selected && void run(selected, "coverage")}
        />
      )}
      <IconButton
        size="sm"
        label={t("run.widget.stop", { name: selected ?? "" })}
        icon={<Square size={13} />}
        disabled={running.length === 0}
        onClick={() => running.forEach((execution) => void stop(execution.id))}
      />
    </div>
  );
}
