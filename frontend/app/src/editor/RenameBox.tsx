import { Button, Checkbox, Input } from "@devforge/ui";
import { useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { create } from "zustand";

/** What the user chose: the new name, whether mentions in comments and strings change too, and
 * whether to look the changes over first. */
export interface RenameChoice {
  name: string;
  mentions: boolean;
  preview: boolean;
}

interface Asked {
  name: string;
  /** Where the name is on screen. */
  left: number;
  top: number;
  /** Whether to offer mentions in comments and strings. */
  textOccurrences: boolean;
}

interface BoxState {
  asked: Asked | null;
  done: ((choice: RenameChoice | null) => void) | null;
}

const useBox = create<BoxState>()(() => ({ asked: null, done: null }));

/** Asks the new name of `asked.name`, below it on screen; `null` when the user closed it. */
export function askRename(asked: Asked): Promise<RenameChoice | null> {
  useBox.getState().done?.(null);
  return new Promise((resolve) => useBox.setState({ asked, done: resolve }));
}

function finish(choice: RenameChoice | null) {
  const { done } = useBox.getState();
  useBox.setState({ asked: null, done: null });
  done?.(choice);
}

function Box({ asked }: { asked: Asked }) {
  const { t } = useTranslation();
  const [name, setName] = useState(asked.name);
  const [mentions, setMentions] = useState(asked.textOccurrences);
  const input = useRef<HTMLInputElement>(null);
  useEffect(() => {
    requestAnimationFrame(() => input.current?.select());
  }, []);
  const ready = name.trim() !== "";
  const submit = (preview: boolean) => ready && finish({ name: name.trim(), mentions, preview });
  const left = Math.max(8, Math.min(asked.left, window.innerWidth - 336));
  const top = Math.min(asked.top + 4, window.innerHeight - 140);
  return (
    <div
      role="dialog"
      aria-label={t("editor.rename.title")}
      style={{ left, top }}
      className="fixed z-modal flex w-[320px] animate-pop-in flex-col gap-2 rounded-popover bg-elevated p-3 shadow-modal"
      onKeyDown={(event) => {
        if (event.key === "Escape") finish(null);
        else if (event.key === "Enter") submit(event.shiftKey);
        else return;
        event.preventDefault();
        event.stopPropagation();
      }}
    >
      <div className="text-xs text-fg-muted">{t("editor.rename.title")}</div>
      <Input ref={input} value={name} onValueChange={setName} aria-label={t("editor.rename.name")} className="font-mono" />
      {asked.textOccurrences ? <Checkbox checked={mentions} onCheckedChange={setMentions} label={t("editor.rename.mentions")} /> : null}
      <div className="flex items-center justify-end gap-2">
        <Button variant="ghost" size="sm" disabled={!ready} onClick={() => submit(true)}>
          {t("editor.rename.preview")}
        </Button>
        <Button variant="primary" size="sm" disabled={!ready} onClick={() => submit(false)}>
          {t("editor.rename.apply")}
        </Button>
      </div>
    </div>
  );
}

/** The new name for Refactor > Rename, asked beside the name in the editor. */
export function RenameBox() {
  const asked = useBox((state) => state.asked);
  if (!asked) return null;
  return (
    <div className="fixed inset-0 z-modal" onPointerDown={(event) => event.target === event.currentTarget && finish(null)}>
      <Box key={`${asked.name}:${asked.left}:${asked.top}`} asked={asked} />
    </div>
  );
}
