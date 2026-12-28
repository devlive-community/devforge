// An ordered list in a run configuration's form: names taken from what there is, moved up and
// down, left out again.

import { IconButton, Select } from "@devforge/ui";
import { ArrowDown, ArrowUp, X } from "lucide-react";
import type { ReactNode } from "react";
import { useTranslation } from "react-i18next";

import { moved } from "./group.ts";

export function OrderedNames({
  title,
  hint,
  names,
  offered,
  add,
  action,
  onChange,
}: {
  title: string;
  hint: string;
  names: string[];
  /** What can be added; what is in the list already is not offered. */
  offered: string[];
  /** What the list to add from says. */
  add: string;
  /** Another way to add, beside that list. */
  action?: ReactNode;
  onChange: (names: string[]) => void;
}) {
  const { t } = useTranslation();
  const left = offered.filter((name) => !names.includes(name));
  return (
    <div role="group" aria-label={title} className="grid grid-cols-[10rem_1fr] items-start gap-3 py-1.5">
      <span className="pt-1.5 text-[13px] text-fg">{title}</span>
      <div className="flex min-w-0 flex-col gap-1.5">
        {names.length > 0 && (
          <ul className="rounded-control border border-border p-1">
            {names.map((name, index) => (
              <li key={name} className="flex h-7 items-center gap-1 pl-2 text-[13px] text-fg">
                <span className="min-w-0 flex-1 truncate" title={name}>
                  {name}
                </span>
                <IconButton
                  size="sm"
                  label={t("run.ordered.up", { name })}
                  icon={<ArrowUp size={13} />}
                  disabled={index === 0}
                  onClick={() => onChange(moved(names, index, -1))}
                />
                <IconButton
                  size="sm"
                  label={t("run.ordered.down", { name })}
                  icon={<ArrowDown size={13} />}
                  disabled={index === names.length - 1}
                  onClick={() => onChange(moved(names, index, 1))}
                />
                <IconButton
                  size="sm"
                  label={t("run.ordered.remove", { name })}
                  icon={<X size={13} />}
                  onClick={() => onChange(names.filter((other) => other !== name))}
                />
              </li>
            ))}
          </ul>
        )}
        <div className="flex items-center gap-2">
          <div className="min-w-0 flex-1">
            <Select
              aria-label={add}
              value={null}
              placeholder={left.length > 0 ? add : t("run.ordered.none")}
              disabled={left.length === 0}
              options={left.map((name) => ({ value: name, label: name }))}
              onValueChange={(name) => onChange([...names, name])}
            />
          </div>
          {action}
        </div>
        <p className="text-xs text-fg-muted">{hint}</p>
      </div>
    </div>
  );
}
