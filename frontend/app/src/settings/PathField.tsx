import { IconButton, Input, type MenuEntry, Tooltip, toast } from "@devforge/ui";
import { FolderOpen } from "lucide-react";
import { useEffect, useState, type MouseEvent } from "react";
import { useTranslation } from "react-i18next";

import { Loading } from "../chrome/Loading.tsx";
import { openMenu } from "../chrome/contextMenu.tsx";
import { core } from "../dfp.ts";
import { errorText } from "../errors.ts";
import { type Detected, pathStatus } from "./paths.ts";

interface Props {
  settingKey: string;
  value: unknown;
  /** Whether a program or a folder is wanted. */
  want: "file" | "directory";
  /** Whether the plugin finds what there is. */
  detects: boolean;
  disabled: boolean;
  onCommit: (value: string | null) => void;
}

async function ask<T>(method: string, params: unknown): Promise<T> {
  const client = await core();
  if (!client) throw new Error("no core");
  return client.request<T>(method, params);
}

/**
 * A program or folder of this computer: found by itself, picked from what was found or with the
 * system's dialog, or typed. The line below always has its place, so nothing moves once it is known.
 */
export function PathField({ settingKey, value, want, detects, disabled, onCommit }: Props) {
  const { t } = useTranslation();
  const stored = typeof value === "string" ? value : "";
  const [text, setText] = useState(stored);
  const [found, setFound] = useState<Detected | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  useEffect(() => setText(stored), [stored]);
  useEffect(() => {
    if (!detects) return;
    let current = true;
    setProblem(null);
    ask<Detected>("settings/detect", { key: settingKey }).then(
      (answer) => current && setFound(answer),
      (reason: unknown) => current && setProblem(errorText(reason)),
    );
    return () => {
      current = false;
    };
  }, [detects, settingKey, stored]);

  const choose = (path: string) => {
    if (path.trim() !== stored) onCommit(path.trim() || null);
  };
  const pick = async (method: "shell/pickFile" | "shell/pickFolder") => {
    try {
      const { path } = await ask<{ path: string | null }>(method, null);
      if (path) choose(path);
    } catch (reason) {
      toast({ title: errorText(reason), tone: "danger" });
    }
  };
  const browse = (event: MouseEvent<HTMLElement>) => {
    const choices = found?.choices ?? [];
    if (want === "directory" && choices.length === 0) return void pick("shell/pickFolder");
    const entries: MenuEntry[] = choices.map(({ value: path, detail }) => ({
      kind: "item",
      id: path,
      label: path,
      shortcut: detail ?? undefined,
      onSelect: () => choose(path),
    }));
    if (entries.length > 0) entries.push({ kind: "separator" });
    if (want === "file") {
      entries.push({ kind: "item", id: "file", label: t("settings.path.chooseFile"), onSelect: () => void pick("shell/pickFile") });
    }
    entries.push({ kind: "item", id: "folder", label: t("settings.path.chooseFolder"), onSelect: () => void pick("shell/pickFolder") });
    const box = event.currentTarget.getBoundingClientRect();
    openMenu({ x: box.left, y: box.bottom + 2 }, entries);
  };

  const status = pathStatus(stored, found);
  const line = problem ?? t(`settings.path.${status.kind}`, { path: status.path });
  const warns = problem !== null || status.kind === "missing" || status.kind === "none";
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
          invalid={status.kind === "missing"}
          disabled={disabled}
          className="w-full"
        />
        <IconButton label={t("settings.path.browse")} icon={<FolderOpen size={15} />} disabled={disabled} onClick={browse} />
      </div>
      {detects && (
        <Tooltip content={line}>
          <p className={`mt-1 h-4 truncate text-xs ${warns ? "text-warning" : "text-fg-muted"}`}>{status.kind === "looking" && !problem ? <Loading>{line}</Loading> : line}</p>
        </Tooltip>
      )}
    </div>
  );
}
