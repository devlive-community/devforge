// How files of a kind are opened: the question about one file, and the parts its answer is made of.

import { Button, Combobox, Modal, cn } from "@devforge/ui";
import { useState } from "react";
import { useTranslation } from "react-i18next";

import type { Way } from "./fileKinds.ts";
import { useOpenWith, type Ways } from "./openWith.ts";

export type Choice = "text" | "like" | "bytes" | "system";

export const choiceOf = (way: Way): Choice => (way === "text" || way === "bytes" || way === "system" ? way : "like");

/** What there is to choose; what was chosen stays there, also when its plugin is gone. */
export const choicesOf = (ways: Ways, way: Way): Choice[] => ["text", "like", ...(ways.bytes || way === "bytes" ? (["bytes"] as const) : []), "system"];

export const optionsOf = (ways: Ways) => ways.kinds.map(({ name, ending }) => ({ value: ending, label: name, detail: ending }));

/** The ways to open files, one of them chosen. */
export function WayPicker({ way, ways, disabled = false, onChange }: { way: Way; ways: Ways; disabled?: boolean; onChange: (way: Way) => void }) {
  const { t } = useTranslation();
  const chosen = choiceOf(way);
  const [like, setLike] = useState(chosen === "like" ? way : "");
  return (
    <div role="radiogroup" aria-label={t("openWith.ways")} className="flex flex-col gap-1">
      {choicesOf(ways, way).map((choice) => (
        <div key={choice} className="flex items-center gap-2">
          <button
            type="button"
            role="radio"
            aria-checked={chosen === choice}
            disabled={disabled}
            onClick={() => onChange(choice === "like" ? like : choice)}
            className={cn(
              "flex min-w-0 flex-1 cursor-default items-start gap-2 rounded-control px-2 py-1.5 text-left outline-none focus-visible:ring-2 focus-visible:ring-ring",
              chosen === choice ? "bg-primary-soft" : "hover:bg-hover",
            )}
          >
            <span className={cn("mt-0.5 flex size-3.5 shrink-0 items-center justify-center rounded-full border", chosen === choice ? "border-primary" : "border-border-strong")}>
              {chosen === choice && <span className="size-1.5 rounded-full bg-primary" />}
            </span>
            <span className="min-w-0">
              <span className="block text-[13px] text-fg">{t(`openWith.${choice}`)}</span>
              <span className="block text-xs text-fg-muted">{t(`openWith.${choice}Hint`)}</span>
            </span>
          </button>
          {choice === "like" && (
            <div className="w-40 shrink-0">
              <Combobox
                value={like}
                options={optionsOf(ways)}
                disabled={disabled}
                placeholder=".json"
                emptyText={t("openWith.noKind")}
                aria-label={t("openWith.kind")}
                onValueChange={(value) => {
                  setLike(value);
                  onChange(value);
                }}
              />
            </div>
          )}
        </div>
      ))}
    </div>
  );
}

/** Whether `way` can be used: an ending needs more than its dot. */
export const usable = (way: Way) => choiceOf(way) !== "like" || /^\.[^\s\\/]+$/.test(way);

export function OpenWithDialog() {
  const question = useOpenWith((state) => state.question);
  return question && <Question key={question.path} {...question} />;
}

function Question({ path, kind, way: before, ways, answer }: NonNullable<ReturnType<typeof useOpenWith.getState>["question"]>) {
  const { t } = useTranslation();
  const [way, setWay] = useState<Way>(before ?? "text");
  const name = path.split(/[\\/]/).pop() ?? path;
  return (
    <Modal
      open
      onOpenChange={(open) => {
        if (!open) answer(null);
      }}
      title={t("openWith.title", { name })}
      description={t("openWith.hint", { kind })}
      closeLabel={t("common.close")}
      size="md"
      footer={
        <>
          <Button variant="ghost" onClick={() => answer(null)}>
            {t("common.cancel")}
          </Button>
          <Button variant="primary" disabled={!usable(way)} onClick={() => answer(way)}>
            {t("openWith.open")}
          </Button>
        </>
      }
    >
      <WayPicker way={way} ways={ways} onChange={setWay} />
    </Modal>
  );
}
