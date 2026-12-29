// The card on which the user answers what an agent asks: choices, or words of their own.

import { Button, Input, cn } from "@devforge/ui";
import { Check, MessageCircleQuestion } from "lucide-react";
import { useState } from "react";
import { useTranslation } from "react-i18next";

import type { Question } from "./questions.ts";

export function Questions({ questions, onAnswer }: { questions: Question[]; onAnswer: (answers: string[][]) => void }) {
  const { t } = useTranslation();
  const [chosen, setChosen] = useState<string[][]>(() => questions.map(() => []));
  const [own, setOwn] = useState<string[]>(() => questions.map(() => ""));
  const [sent, setSent] = useState(false);
  const answers = questions.map((_, i) => [...(chosen[i] ?? []), ...(own[i]?.trim() ? [own[i].trim()] : [])]);
  const any = answers.some((one) => one.length > 0);
  const put = <T,>(all: T[], at: number, value: T) => all.map((one, i) => (i === at ? value : one));
  const send = (given: string[][]) => {
    setSent(true);
    onAnswer(given);
  };
  return (
    <div role="group" aria-label={t("ai.questions.title")} className="flex flex-col gap-3 rounded-md border border-warning bg-bg p-3 text-xs">
      {questions.map((question, i) => (
        <div key={i} role={question.multiple ? "group" : "radiogroup"} aria-label={question.question} className="flex flex-col gap-1.5">
          <p className="flex items-start gap-1.5 text-[13px] text-fg">
            <MessageCircleQuestion size={14} className="mt-0.5 shrink-0 text-warning" />
            <span className="min-w-0 break-words whitespace-pre-wrap">{question.question}</span>
          </p>
          {question.multiple ? <p className="text-fg-muted">{t("ai.questions.several")}</p> : null}
          {question.options.map(({ label, description }) => {
            const on = chosen[i]?.includes(label) ?? false;
            return (
              <button
                key={label}
                type="button"
                role={question.multiple ? "checkbox" : "radio"}
                aria-checked={on}
                aria-label={label}
                disabled={sent}
                onClick={() => {
                  const now = chosen[i] ?? [];
                  if (question.multiple) return setChosen(put(chosen, i, on ? now.filter((one) => one !== label) : [...now, label]));
                  setChosen(put(chosen, i, on ? [] : [label]));
                  setOwn(put(own, i, ""));
                }}
                className={cn(
                  "flex items-start gap-2 rounded-md border px-2 py-1.5 text-left outline-none focus-visible:ring-2 focus-visible:ring-ring disabled:opacity-60",
                  on ? "border-primary bg-primary-soft" : "border-border hover:bg-hover",
                )}
              >
                <span className="flex min-w-0 flex-1 flex-col gap-0.5">
                  <span className="break-words text-fg">{label}</span>
                  {description ? <span className="break-words text-fg-muted">{description}</span> : null}
                </span>
                <Check size={12} className={cn("mt-0.5 shrink-0 text-primary", !on && "invisible")} />
              </button>
            );
          })}
          <Input
            type={question.secret ? "password" : "text"}
            autoComplete="off"
            value={own[i] ?? ""}
            disabled={sent}
            placeholder={t(question.options.length ? "ai.questions.other" : "ai.questions.own")}
            aria-label={t("ai.questions.ownTo", { question: question.question })}
            onValueChange={(text) => {
              setOwn(put(own, i, text));
              if (text && !question.multiple) setChosen(put(chosen, i, []));
            }}
            onKeyDown={(event) => {
              if (event.key === "Enter" && !event.nativeEvent.isComposing && any && !sent) send(answers);
            }}
          />
        </div>
      ))}
      <div className="flex items-center gap-1.5">
        <Button size="sm" disabled={!any || sent} onClick={() => send(answers)}>
          {t("ai.questions.answer")}
        </Button>
        <Button size="sm" variant="ghost" disabled={sent} title={t("ai.questions.skipHint")} onClick={() => send(questions.map(() => []))}>
          {t("ai.questions.skip")}
        </Button>
      </div>
    </div>
  );
}
