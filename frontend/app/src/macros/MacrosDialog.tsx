import { MOST_TIMES } from "@devforge/editor";
import { Button, Empty, IconButton, Input, Modal } from "@devforge/ui";
import { Trash2 } from "lucide-react";
import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";

import { boot } from "../boot.ts";
import { deleteMacro, play, saveMacro, useMacros, type Macro } from "./store.ts";
import { summary } from "./steps.ts";

/** The macros: the last one recorded can be given a name, each is played or deleted. */
export function MacrosDialog() {
  const { t } = useTranslation();
  const listed = useMacros((state) => state.listed);
  const [times, setTimes] = useState("1");
  const [name, setName] = useState("");
  const open = listed !== null;
  useEffect(() => {
    if (open) {
      setTimes("1");
      setName("");
    }
  }, [open]);
  const close = () => useMacros.setState({ listed: null });
  const count = /^\d+$/.test(times.trim()) ? Number(times) : 0;
  const right = count >= 1 && count <= MOST_TIMES;
  const word = (kind: string) => String(t(`macros.step.${kind}` as never));
  const run = (macro: Macro) => {
    close();
    // Once the dialog has given the focus back.
    setTimeout(() => void play(macro.steps, count));
  };
  const save = async (macro: Macro) => {
    if (await saveMacro(name.trim(), macro.steps)) setName("");
  };
  const taken = listed?.some((macro) => macro.name !== "" && macro.name === name.trim());

  return (
    <Modal open={open} onOpenChange={(next) => !next && close()} title={t("macros.title")} closeLabel={t("common.close")} dismissible={false} size="lg">
      <div className="flex h-[380px] flex-col gap-3">
        <label className="flex items-center gap-2 text-[13px] text-fg">
          {t("macros.times")}
          <Input value={times} onValueChange={setTimes} inputMode="numeric" size="sm" className="w-20" aria-label={t("macros.times")} />
          {!right && <span className="text-xs text-danger">{t("macros.timesRange", { most: MOST_TIMES })}</span>}
        </label>
        {listed?.length === 0 ? (
          <Empty title={t("macros.empty")} description={t("macros.emptyHint")} className="flex-1" />
        ) : (
          <ul aria-label={t("macros.title")} className="min-h-0 flex-1 overflow-auto rounded-control border border-border">
            {listed?.map((macro) => (
              <li key={macro.id} className="flex items-center gap-2 border-b border-border px-3 py-2 last:border-b-0">
                <div className="min-w-0 flex-1">
                  <div className="text-[13px] text-fg">{macro.name || t("macros.last")}</div>
                  <div className="truncate font-mono text-xs text-fg-muted">{summary(macro.steps, boot().os === "macos", word)}</div>
                  {macro.name === "" && (
                    <div className="mt-2 flex items-center gap-2">
                      <Input value={name} onValueChange={setName} size="sm" className="w-56" placeholder={t("macros.name")} aria-label={t("macros.name")} />
                      <Button size="sm" variant="secondary" disabled={name.trim() === ""} onClick={() => void save(macro)}>
                        {t(taken ? "macros.replace" : "macros.save")}
                      </Button>
                    </div>
                  )}
                </div>
                <Button size="sm" variant="secondary" disabled={!right} onClick={() => run(macro)} aria-label={t("macros.playOne", { name: macro.name || t("macros.last") })}>
                  {t("macros.play")}
                </Button>
                <IconButton size="sm" label={t("macros.delete", { name: macro.name || t("macros.last") })} icon={<Trash2 size={14} />} onClick={() => void deleteMacro(macro.id)} />
              </li>
            ))}
          </ul>
        )}
      </div>
    </Modal>
  );
}
