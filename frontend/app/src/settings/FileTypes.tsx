// How files are opened by the ending of their names: `{ ".a": "text" | "bytes" | "system" | ".json" }`.

import { Combobox, IconButton, Input, Select } from "@devforge/ui";
import { Plus, X } from "lucide-react";
import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";

import { choiceOf, choicesOf, optionsOf, usable } from "../editor/OpenWith.tsx";
import { kindOf, waysOf } from "../editor/fileKinds.ts";
import { loadWays, type Ways } from "../editor/openWith.ts";
import { errorText } from "../errors.ts";

export function FileTypes({ value, disabled, onChange }: { value: unknown; disabled: boolean; onChange: (value: unknown) => void }) {
  const { t } = useTranslation();
  const chosen = waysOf(value);
  const [ways, setWays] = useState<Ways>({ kinds: [], bytes: false });
  const [problem, setProblem] = useState<string | null>(null);
  const [text, setText] = useState("");
  useEffect(() => {
    let current = true;
    loadWays().then(
      (found) => current && setWays(found),
      (reason: unknown) => current && setProblem(errorText(reason)),
    );
    return () => {
      current = false;
    };
  }, []);
  const typed = text.trim().toLowerCase();
  // "a" and "*.a" are both meant as ".a".
  const kind = typed && kindOf(typed.startsWith("*.") ? typed.slice(1) : typed.includes(".") ? typed : `.${typed}`);
  const add = () => {
    if (!kind || kind in chosen) return;
    onChange({ ...chosen, [kind]: "text" });
    setText("");
  };
  return (
    <div className="flex w-80 flex-col gap-1">
      {Object.entries(chosen).map(([kind, way]) => (
        <div key={kind} className="flex items-center gap-1">
          <span className="w-16 shrink-0 truncate font-mono text-xs text-fg">{kind}</span>
          <Select
            className="w-28 shrink-0"
            value={choiceOf(way)}
            options={choicesOf(ways, way).map((choice) => ({ value: choice, label: t(`openWith.${choice}`) }))}
            disabled={disabled}
            aria-label={t("openWith.change", { kind })}
            onValueChange={(choice) => onChange({ ...chosen, [kind]: choice === "like" ? ".txt" : choice })}
          />
          <div className="min-w-0 flex-1">
            {choiceOf(way) === "like" && (
              <Combobox
                value={way}
                options={optionsOf(ways)}
                disabled={disabled}
                emptyText={t("openWith.noKind")}
                aria-label={t("openWith.kind")}
                onValueChange={(next) => {
                  if (usable(next)) onChange({ ...chosen, [kind]: next });
                }}
              />
            )}
          </div>
          <IconButton
            label={t("openWith.remove", { kind })}
            icon={<X size={14} />}
            disabled={disabled}
            onClick={() => onChange(Object.fromEntries(Object.entries(chosen).filter(([other]) => other !== kind)))}
          />
        </div>
      ))}
      <div className="flex items-center gap-1">
        <Input
          value={text}
          onValueChange={setText}
          onKeyDown={(event) => {
            if (event.key === "Enter") add();
          }}
          placeholder=".a"
          disabled={disabled}
          aria-label={t("openWith.add")}
          className="w-full"
        />
        <IconButton label={t("openWith.add")} icon={<Plus size={15} />} disabled={disabled || !kind || kind in chosen} onClick={add} />
      </div>
      {problem && <p className="text-xs text-warning">{problem}</p>}
    </div>
  );
}
