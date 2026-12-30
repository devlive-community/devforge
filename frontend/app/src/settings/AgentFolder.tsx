import { IconButton, Input, type MenuEntry, Tooltip, toast } from "@devforge/ui";
import { FolderOpen } from "lucide-react";
import { useEffect, useState, type MouseEvent } from "react";
import { useTranslation } from "react-i18next";

import { within } from "../ai/fileNames.ts";
import { call, workspace } from "../ai/host.ts";
import { Loading } from "../chrome/Loading.tsx";
import { openMenu } from "../chrome/contextMenu.tsx";
import { errorText } from "../errors.ts";
import type { FolderLook } from "./agentFolder.ts";

interface Props {
  value: unknown;
  disabled: boolean;
  onCommit: (value: string | null) => void;
}

/**
 * The folder of the project that is the agent's: one of those agents commonly use, one picked in
 * the project, or typed. The line below says what the open project has there.
 */
export function AgentFolder({ value, disabled, onCommit }: Props) {
  const { t } = useTranslation();
  const stored = typeof value === "string" ? value : "";
  const [text, setText] = useState(stored);
  const [look, setLook] = useState<FolderLook | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const root = workspace();
  useEffect(() => setText(stored), [stored]);
  useEffect(() => {
    let current = true;
    setProblem(null);
    call<FolderLook>("aiAgent/folder", { workspace: root, folder: stored }).then(
      (answer) => current && setLook(answer),
      (reason: unknown) => current && setProblem(errorText(reason)),
    );
    return () => {
      current = false;
    };
  }, [root, stored]);

  const choose = (folder: string) => {
    if (folder.trim() !== stored) onCommit(folder.trim() || null);
  };
  const pick = async (project: string) => {
    try {
      const { path } = await call<{ path: string | null }>("shell/pickFolder");
      if (!path) return;
      const folder = within(project, path);
      if (folder) choose(folder);
      else toast({ title: t("settings.ai.folder.outside"), tone: "danger" });
    } catch (reason) {
      toast({ title: errorText(reason), tone: "danger" });
    }
  };
  const browse = (event: MouseEvent<HTMLElement>) => {
    const entries: MenuEntry[] = (look?.choices ?? []).map((choice) => ({
      kind: "item",
      id: choice.value,
      label: choice.value,
      shortcut: choice.exists ? t("settings.ai.folder.present") : undefined,
      onSelect: () => choose(choice.value),
    }));
    if (root) {
      entries.push({ kind: "separator" });
      entries.push({ kind: "item", id: "folder", label: t("settings.path.chooseFolder"), onSelect: () => void pick(root) });
    }
    const box = event.currentTarget.getBoundingClientRect();
    openMenu({ x: box.left, y: box.bottom + 2 }, entries);
  };

  const invalid = look !== null && look.folder === null;
  const line = () => {
    if (problem) return problem;
    if (!look) return t("settings.path.looking");
    if (look.folder === null) return t("settings.ai.folder.invalid");
    if (!root) return t("settings.ai.folder.noProject");
    if (!look.exists) return t("settings.ai.folder.absent", { folder: look.folder });
    return t("settings.ai.folder.holds", { commands: look.commands, skills: look.skills, agents: look.agents, memory: look.memory });
  };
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
          invalid={invalid}
          disabled={disabled}
          className="w-full"
        />
        <IconButton label={t("settings.path.browse")} icon={<FolderOpen size={15} />} disabled={disabled} onClick={browse} />
      </div>
      <Tooltip content={line()}>
        <p className={`mt-1 h-4 truncate text-xs ${problem || invalid ? "text-warning" : "text-fg-muted"}`}>{look || problem ? line() : <Loading>{line()}</Loading>}</p>
      </Tooltip>
    </div>
  );
}
