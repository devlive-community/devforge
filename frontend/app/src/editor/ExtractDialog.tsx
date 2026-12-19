import { Button, Checkbox, Combobox, Modal, popupItem } from "@devforge/ui";
import { useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { create } from "zustand";

/** What an expression becomes. */
export type ExtractKind = "variable" | "constant" | "field" | "parameter" | "method";

/** An expression around the cursor, offsets in UTF-16. */
export interface ExtractChoice {
  start: number;
  end: number;
  text: string;
}

/** The expression taken, as the language's service says. */
export interface ExtractTarget {
  start: number;
  end: number;
  type: string;
  names: string[];
  occurrences: number;
  /** A method's parameters as it declares them (`int count`). */
  parameters?: string[];
}

/** The name, whether every occurrence goes, and whether to look the changes over first. */
export interface ExtractAnswer {
  name: string;
  all: boolean;
  preview: boolean;
}

type Asked =
  | { step: "choose"; kind: ExtractKind; choices: ExtractChoice[]; hover: (choice: ExtractChoice) => void }
  | { step: "name"; kind: ExtractKind; target: ExtractTarget };

interface DialogState {
  asked: Asked | null;
  done: ((answer: unknown) => void) | null;
}

const useDialog = create<DialogState>()(() => ({ asked: null, done: null }));

function ask<T>(asked: Asked): Promise<T | null> {
  useDialog.getState().done?.(null);
  return new Promise((resolve) => useDialog.setState({ asked, done: resolve as (answer: unknown) => void }));
}

function finish(answer: unknown) {
  const { done } = useDialog.getState();
  useDialog.setState({ asked: null, done: null });
  done?.(answer);
}

/** Asks which of the expressions around the cursor to extract; `hover` shows one in the editor. */
export function chooseExpression(
  kind: ExtractKind,
  choices: ExtractChoice[],
  hover: (choice: ExtractChoice) => void,
): Promise<ExtractChoice | null> {
  return ask<ExtractChoice>({ step: "choose", kind, choices, hover });
}

/** Asks the name of what `target` becomes; `null` when the user closed the dialog. */
export function askExtract(kind: ExtractKind, target: ExtractTarget): Promise<ExtractAnswer | null> {
  return ask<ExtractAnswer>({ step: "name", kind, target });
}

function Choose({ asked }: { asked: Extract<Asked, { step: "choose" }> }) {
  return (
    <div className="flex max-h-80 flex-col overflow-auto p-2">
      {asked.choices.map((choice) => (
        <button
          key={`${choice.start}:${choice.end}`}
          type="button"
          className={`${popupItem} truncate font-mono hover:bg-primary hover:text-fg-on-primary`}
          onMouseEnter={() => asked.hover(choice)}
          onFocus={() => asked.hover(choice)}
          onClick={() => finish(choice)}
        >
          {choice.text}
        </button>
      ))}
    </div>
  );
}

function Name({ asked }: { asked: Extract<Asked, { step: "name" }> }) {
  const { t } = useTranslation();
  const { target } = asked;
  const [name, setName] = useState(target.names[0] ?? "");
  const [all, setAll] = useState(target.occurrences > 1);
  const options = useMemo(() => target.names.map((n) => ({ value: n, label: n })), [target]);
  const ready = name.trim() !== "";
  const submit = (preview: boolean) => ready && finish({ name: name.trim(), all, preview } satisfies ExtractAnswer);
  return (
    <form
      className="flex flex-col gap-3 p-4"
      onSubmit={(event) => {
        event.preventDefault();
        submit(false);
      }}
    >
      <label className="flex flex-col gap-1 text-[13px]">
        {t("editor.extract.name")}
        <Combobox value={name} onValueChange={setName} options={options} aria-label={t("editor.extract.name")} className="font-mono" />
      </label>
      {asked.kind === "method" ? (
        <div className="flex flex-col gap-1 text-[13px]">
          {t("editor.extract.signature")}
          <div className="rounded-[4px] bg-hover px-2 py-1 font-mono text-[12px] text-fg-muted">
            {`${target.type} ${name.trim() || "…"}(${(target.parameters ?? []).join(", ")})`}
          </div>
        </div>
      ) : (
        <div className="font-mono text-[12px] text-fg-muted">{t("editor.extract.type", { type: target.type })}</div>
      )}
      {target.occurrences > 1 ? (
        <Checkbox checked={all} onCheckedChange={setAll} label={t("editor.extract.all", { count: target.occurrences })} />
      ) : null}
      <div className="flex items-center justify-end gap-2">
        <Button variant="ghost" onClick={() => finish(null)}>
          {t("common.cancel")}
        </Button>
        <Button variant="secondary" disabled={!ready} onClick={() => submit(true)}>
          {t("editor.extract.preview")}
        </Button>
        <Button variant="primary" type="submit" disabled={!ready}>
          {t("editor.extract.apply")}
        </Button>
      </div>
    </form>
  );
}

/** Refactor > Extract: which expression, then the name of what it becomes. */
export function ExtractDialog() {
  const { t } = useTranslation();
  const asked = useDialog((state) => state.asked);
  const title = asked ? (asked.step === "choose" ? t("editor.extract.choose") : t(`editor.extract.${asked.kind}`)) : "";
  return (
    <Modal open={asked !== null} onOpenChange={(next) => !next && finish(null)} title={title} closeLabel={t("common.close")}>
      {asked?.step === "choose" ? <Choose asked={asked} /> : null}
      {asked?.step === "name" ? <Name key={`${asked.target.start}:${asked.target.end}`} asked={asked} /> : null}
    </Modal>
  );
}
