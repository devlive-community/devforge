import { Button, ConfirmDialog, IconButton, Input, Modal, Select, Tooltip, toast } from "@devforge/ui";
import { FolderInput, PencilLine, PencilOff, Plus, Power, PowerOff, Trash2 } from "lucide-react";
import { useCallback, useEffect, useState } from "react";
import { useTranslation } from "react-i18next";

import { within } from "../ai/fileNames.ts";
import { call, workspace } from "../ai/host.ts";
import { Loading } from "../chrome/Loading.tsx";
import { follow } from "../dfp.ts";
import { openFile } from "../editor/store.ts";
import { errorText } from "../errors.ts";
import type { Extra, Extras } from "./agentFolder.ts";
import { closeSettings } from "./store.ts";

const KINDS = ["skill", "agent", "command"] as const;
type Kind = (typeof KINDS)[number];

/**
 * What the agent is given besides its tools: the skills, agents, commands, rules and memory it
 * finds in the open project and in the user's own folder, to open, make, take over, turn off or
 * remove.
 * The list keeps its height whatever it holds.
 */
export function AgentExtras({
  disabled,
  onFolder,
  onChanging,
  onOff,
}: {
  disabled: boolean;
  onFolder: (folder: string) => void;
  onChanging: (files: string[]) => void;
  onOff: (files: string[]) => void;
}) {
  const { t } = useTranslation();
  const root = workspace();
  const [whose, setWhose] = useState<"project" | "own">(root ? "project" : "own");
  const [extras, setExtras] = useState<Extras | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const [asked, setAsked] = useState<Extra | null>(null);
  const [making, setMaking] = useState(false);
  const [busy, setBusy] = useState(false);
  const scope = whose === "project" ? root : null;

  const load = useCallback(
    () =>
      call<Extras>("aiAgent/extras", { workspace: scope }).then(
        (found) => {
          setExtras(found);
          setProblem(null);
        },
        (reason: unknown) => setProblem(errorText(reason)),
      ),
    [scope],
  );
  useEffect(() => {
    void load();
    return follow("settings/changed", () => void load());
  }, [load]);

  const tell = (reason: unknown) => toast({ title: errorText(reason), tone: "danger" });
  const show = (path: string) => {
    closeSettings();
    void openFile(path);
  };
  const take = async () => {
    try {
      const { path } = await call<{ path: string | null }>("shell/pickFolder");
      if (!path) return;
      setBusy(true);
      await call("aiAgent/extraTake", { workspace: scope, path });
      await load();
    } catch (reason) {
      tell(reason);
    } finally {
      setBusy(false);
    }
  };
  const remove = async (item: Extra) => {
    const gone = await call("aiAgent/extraRemove", { workspace: scope, path: item.path }).then(
      () => true,
      (reason: unknown) => void tell(reason),
    );
    // Another one made in its place starts without it.
    if (gone && changing.includes(item.path)) onChanging(changing.filter((path) => path !== item.path));
    if (gone && off.includes(item.path)) onOff(off.filter((path) => path !== item.path));
    setAsked(null);
    await load();
  };

  const changing = extras?.changing ?? [];
  const off = extras?.off ?? [];
  const items = extras?.items ?? [];
  const other = extras?.elsewhere[0];
  const folder = extras?.folder ?? "";
  const line = problem ?? (extras ? (scope && within(scope, folder)) || folder : "");
  return (
    <div className="flex w-[26rem] flex-col gap-2">
      <div className="flex items-center gap-1.5">
        <div className="min-w-0 flex-1">
          <Select
            size="sm"
            aria-label={t("settings.ai.extra.whose")}
            value={whose}
            onValueChange={(next: string) => setWhose(next as "project" | "own")}
            options={[...(root ? [{ value: "project", label: t("settings.ai.extra.project") }] : []), { value: "own", label: t("settings.ai.extra.own") }]}
          />
        </div>
        <Button size="sm" variant="secondary" disabled={disabled || busy} onClick={() => setMaking(true)}>
          <Plus size={13} />
          {t("settings.ai.extra.new")}
        </Button>
        <IconButton size="sm" label={t("settings.ai.extra.take")} icon={<FolderInput size={14} />} disabled={disabled || busy} onClick={() => void take()} />
      </div>
      <ul aria-label={t("settings.ai.extras")} className="h-44 overflow-y-auto rounded-md border border-border">
        {!extras && !problem ? (
          <li className="flex h-full items-center justify-center">
            <Loading />
          </li>
        ) : null}
        {extras && items.length === 0 ? <li className="p-2 text-xs text-fg-muted">{t("settings.ai.extra.empty")}</li> : null}
        {items.map((item) => (
          <li key={item.path} className="flex h-8 items-center gap-2 pr-1 pl-2 text-xs">
            <span className="w-14 shrink-0 text-fg-muted">{t(`settings.ai.extra.part.${item.part}`)}</span>
            <Tooltip content={item.path}>
              <button type="button" aria-label={item.name} className="flex min-w-0 flex-1 items-baseline gap-2 text-left hover:underline" onClick={() => show(item.path)}>
                <span className={`shrink-0 ${off.includes(item.path) ? "text-fg-muted line-through" : "text-fg"}`}>{item.name}</span>
                <span className="min-w-0 truncate text-fg-muted">{item.description}</span>
              </button>
            </Tooltip>
            {item.part === "agent" ? (
              <IconButton
                size="sm"
                active={changing.includes(item.path)}
                aria-pressed={changing.includes(item.path)}
                label={t(changing.includes(item.path) ? "settings.ai.extra.mayChange" : "settings.ai.extra.onlyReads", { name: item.name })}
                icon={changing.includes(item.path) ? <PencilLine size={13} /> : <PencilOff size={13} />}
                disabled={disabled}
                onClick={() => onChanging(changing.includes(item.path) ? changing.filter((path) => path !== item.path) : [...changing, item.path])}
              />
            ) : null}
            {item.part === "rules" || item.part === "memory" ? null : (
              <IconButton
                size="sm"
                active={!off.includes(item.path)}
                aria-pressed={!off.includes(item.path)}
                label={t(off.includes(item.path) ? "settings.ai.extra.isOff" : "settings.ai.extra.isOn", { name: item.name })}
                icon={off.includes(item.path) ? <PowerOff size={13} /> : <Power size={13} />}
                disabled={disabled}
                onClick={() => onOff(off.includes(item.path) ? off.filter((path) => path !== item.path) : [...off, item.path])}
              />
            )}
            <IconButton size="sm" label={t("settings.ai.extra.remove", { name: item.name })} icon={<Trash2 size={13} />} disabled={disabled} onClick={() => setAsked(item)} />
          </li>
        ))}
      </ul>
      <Tooltip content={line}>
        <p className={`h-4 truncate text-xs ${problem ? "text-warning" : "text-fg-muted"}`}>{line}</p>
      </Tooltip>
      {other ? (
        <div className="flex items-center gap-2 rounded-md bg-hover px-2 py-1 text-xs text-fg-muted">
          <span className="min-w-0 flex-1">{t("settings.ai.extra.elsewhere", { folder: other.folder, count: other.count })}</span>
          <Button size="sm" variant="secondary" disabled={disabled} onClick={() => onFolder(other.folder)}>
            {t("settings.ai.extra.use", { folder: other.folder })}
          </Button>
        </div>
      ) : null}
      {making ? <NewExtra scope={scope} onDone={(path) => (path ? show(path) : setMaking(false))} /> : null}
      <ConfirmDialog
        open={asked !== null}
        onOpenChange={(open) => !open && setAsked(null)}
        title={t("settings.ai.extra.removeTitle", { name: asked?.name ?? "" })}
        message={t(whose === "project" ? "settings.ai.extra.removeProject" : "settings.ai.extra.removeOwn")}
        confirmLabel={t("settings.ai.extra.removeConfirm")}
        cancelLabel={t("common.cancel")}
        closeLabel={t("common.close")}
        danger
        onConfirm={() => asked && void remove(asked)}
      />
    </div>
  );
}

/** Asks what a new one is called and is for; its file then opens in the editor. */
function NewExtra({ scope, onDone }: { scope: string | null; onDone: (path: string | null) => void }) {
  const { t } = useTranslation();
  const [part, setPart] = useState<Kind>("skill");
  const [name, setName] = useState("");
  const [description, setDescription] = useState("");
  const [problem, setProblem] = useState("");
  const [busy, setBusy] = useState(false);
  const fits = /^[\p{L}\p{N}_-]{1,64}$/u.test(name.trim());
  const make = async () => {
    if (!fits || !description.trim() || busy) return;
    setBusy(true);
    try {
      const input = { workspace: scope, part, name: name.trim(), description: description.trim(), text: t(`settings.ai.extra.start.${part}`) };
      onDone((await call<{ path: string }>("aiAgent/extraMake", input)).path);
    } catch (reason) {
      setProblem(errorText(reason));
      setBusy(false);
    }
  };
  return (
    <Modal
      open
      size="sm"
      busy={busy}
      onOpenChange={(open) => !open && onDone(null)}
      title={t("settings.ai.extra.newTitle")}
      closeLabel={t("common.close")}
      footer={
        <>
          <Button size="sm" variant="ghost" disabled={busy} onClick={() => onDone(null)}>
            {t("common.cancel")}
          </Button>
          <Button size="sm" variant="primary" disabled={!fits || !description.trim() || busy} onClick={() => void make()}>
            {t("settings.ai.extra.make")}
          </Button>
        </>
      }
    >
      <form
        className="flex flex-col gap-2"
        onSubmit={(event) => {
          event.preventDefault();
          void make();
        }}
      >
        <Select
          size="sm"
          aria-label={t("settings.ai.extra.kind")}
          value={part}
          onValueChange={(next: string) => setPart(next as Kind)}
          options={KINDS.map((kind) => ({ value: kind, label: t(`settings.ai.extra.part.${kind}`) }))}
        />
        <p className="min-h-8 text-xs text-fg-muted">{t(`settings.ai.extra.about.${part}`)}</p>
        <Input size="sm" aria-label={t("settings.ai.extra.name")} placeholder={t("settings.ai.extra.name")} value={name} invalid={name !== "" && !fits} onValueChange={setName} />
        <Input size="sm" aria-label={t("settings.ai.extra.for")} placeholder={t("settings.ai.extra.for")} value={description} onValueChange={setDescription} />
        <button type="submit" hidden />
        <p className={`min-h-4 text-xs ${problem ? "text-danger" : "text-fg-muted"}`}>{problem || t("settings.ai.extra.nameHint")}</p>
      </form>
    </Modal>
  );
}
