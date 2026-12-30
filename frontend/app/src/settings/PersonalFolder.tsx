import { Button, IconButton, Input, type MenuEntry, Tooltip, toast } from "@devforge/ui";
import { FolderOpen } from "lucide-react";
import { useEffect, useState, type MouseEvent } from "react";
import { useTranslation } from "react-i18next";

import { call } from "../ai/host.ts";
import { Loading } from "../chrome/Loading.tsx";
import { openMenu } from "../chrome/contextMenu.tsx";
import { openFile } from "../editor/store.ts";
import { errorText } from "../errors.ts";
import type { PersonalLook } from "./agentFolder.ts";
import { closeSettings } from "./store.ts";

interface Props {
  value: unknown;
  disabled: boolean;
  onCommit: (value: string | null) => void;
}

/**
 * The user's own folder for the agent, which counts in every project: DevForge's, that of another
 * agent, one picked, or typed.
 */
export function PersonalFolder({ value, disabled, onCommit }: Props) {
  const { t } = useTranslation();
  const stored = typeof value === "string" ? value : "";
  const [text, setText] = useState(stored);
  const [look, setLook] = useState<PersonalLook | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  useEffect(() => setText(stored), [stored]);
  useEffect(() => {
    let current = true;
    setProblem(null);
    call<PersonalLook>("aiAgent/personal", { folder: stored }).then(
      (answer) => current && setLook(answer),
      (reason: unknown) => current && setProblem(errorText(reason)),
    );
    return () => {
      current = false;
    };
  }, [stored]);

  const choose = (folder: string) => {
    if (folder.trim() !== stored) onCommit(folder.trim() || null);
  };
  const tell = (reason: unknown) => toast({ title: errorText(reason), tone: "danger" });
  const pick = async () => {
    try {
      const { path } = await call<{ path: string | null }>("shell/pickFolder");
      if (path) choose(path);
    } catch (reason) {
      tell(reason);
    }
  };
  const browse = (event: MouseEvent<HTMLElement>) => {
    const entries: MenuEntry[] = [
      { kind: "item", id: "own", label: t("settings.ai.personal.own"), onSelect: () => choose("") },
      ...(look?.choices ?? []).map((path): MenuEntry => ({ kind: "item", id: path, label: path, onSelect: () => choose(path) })),
      { kind: "separator" },
      { kind: "item", id: "folder", label: t("settings.path.chooseFolder"), onSelect: () => void pick() },
    ];
    const box = event.currentTarget.getBoundingClientRect();
    openMenu({ x: box.left, y: box.bottom + 2 }, entries);
  };
  const show = (path: string) => {
    closeSettings();
    void openFile(path);
  };
  const rules = () => call<{ path: string }>("aiAgent/personalRules").then(({ path }) => show(path), tell);
  const invalid = look !== null && look.folder === null;
  const line = problem ?? (look ? (look.folder ?? t("settings.ai.personal.invalid")) : t("settings.path.looking"));
  return (
    <div className="w-80">
      <div className="flex items-center gap-1">
        <Input
          value={text}
          onValueChange={setText}
          onBlur={() => choose(text)}
          onKeyDown={(event) => {
            if (event.key === "Enter") choose(text);
          }}
          placeholder={t("settings.ai.personal.own")}
          invalid={invalid}
          disabled={disabled}
          className="w-full"
        />
        <IconButton label={t("settings.path.browse")} icon={<FolderOpen size={15} />} disabled={disabled} onClick={browse} />
      </div>
      <Tooltip content={line}>
        <p className={`mt-1 h-4 truncate text-xs ${problem || invalid ? "text-warning" : "text-fg-muted"}`}>{look || problem ? line : <Loading>{line}</Loading>}</p>
      </Tooltip>
      <Button size="sm" className="mt-2" disabled={invalid || look === null} onClick={() => void rules()}>
        {t("settings.ai.personal.editRules")}
      </Button>
    </div>
  );
}
