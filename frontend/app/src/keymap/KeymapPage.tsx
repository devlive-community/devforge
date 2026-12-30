// The keymap page of the settings dialog: every action's keys, changed by recording new ones.

import { Button, IconButton, Input, Kbd, Spinner, cn, toast } from "@devforge/ui";
import { Plus, RotateCcw, Search, TriangleAlert, X } from "lucide-react";
import { useCallback, useEffect, useMemo, useRef, useState, type KeyboardEvent } from "react";
import { useTranslation } from "react-i18next";

import { boot } from "../boot.ts";
import { formatKeybinding, keystrokes } from "../chrome/format.ts";
import { core, follow } from "../dfp.ts";
import { errorText } from "../errors.ts";
import { MAX_CHORD, keystroke } from "./keys.ts";
import { SchemeSelect } from "./SchemeSelect.tsx";
import { clashes, conflicting, filterActions, nameOf, type KeymapAction, type KeymapView } from "./view.ts";

/** The settings dialog's page id for the keymap; settings pages never take this form. */
export const KEYMAP_PAGE = ":keymap";

async function call<T>(method: string, params: unknown = null): Promise<T> {
  const client = await core();
  if (!client) throw new Error("no core");
  return client.request<T>(method, params);
}

/** Takes the keys pressed while it has focus, up to a chord, and offers to add them. */
function Recorder({
  view,
  action,
  mac,
  onSave,
  onCancel,
}: {
  view: KeymapView;
  action: KeymapAction;
  mac: boolean;
  onSave: (sequence: string) => void;
  onCancel: () => void;
}) {
  const { t } = useTranslation();
  const [strokes, setStrokes] = useState<string[]>([]);
  const field = useRef<HTMLDivElement>(null);
  // Ready for keys as soon as it shows.
  useEffect(() => field.current?.focus(), []);
  const sequence = strokes.join(" ");
  const others = sequence ? clashes(view.actions, action.id, sequence) : [];
  const owned = action.keybindings.includes(sequence);

  const record = (event: KeyboardEvent<HTMLDivElement>) => {
    // Every key goes to the recording, none to the dialog or the window's bindings.
    event.preventDefault();
    event.stopPropagation();
    if (event.repeat) return;
    const stroke = keystroke(event);
    if (!stroke) return;
    setStrokes((current) => (current.length >= MAX_CHORD ? [stroke] : [...current, stroke]));
  };

  return (
    <div className="mt-2 rounded-control border border-border bg-surface-2 p-2">
      <div
        role="textbox"
        aria-label={t("keymap.recordLabel")}
        ref={field}
        tabIndex={0}
        onKeyDown={record}
        className="flex h-control-md items-center gap-2 rounded-control border border-border-strong bg-surface px-2 text-[13px] text-fg-muted outline-none focus-visible:ring-2 focus-visible:ring-ring"
      >
        {strokes.length === 0 ? t("keymap.recordHint") : <Kbd keys={keystrokes(sequence, mac)} />}
        {strokes.length === 1 && <span className="text-xs text-fg-subtle">{t("keymap.chordHint")}</span>}
      </div>
      {others.length > 0 && (
        <p className="mt-1.5 flex items-center gap-1 text-xs text-warning">
          <TriangleAlert size={12} />
          {t("keymap.alsoUsedBy", { actions: others.map((other) => nameOf(view.actions, other)).join(", ") })}
        </p>
      )}
      <div className="mt-2 flex justify-end gap-1.5">
        <Button
          size="sm"
          variant="ghost"
          onClick={() => {
            setStrokes([]);
            field.current?.focus();
          }}
          disabled={strokes.length === 0}
        >
          {t("keymap.clear")}
        </Button>
        <Button size="sm" variant="ghost" onClick={onCancel}>
          {t("common.cancel")}
        </Button>
        <Button size="sm" variant="primary" disabled={!sequence || owned} onClick={() => onSave(sequence)}>
          {t("keymap.add")}
        </Button>
      </div>
    </div>
  );
}

function ActionRow({
  view,
  action,
  mac,
  recording,
  onRecord,
  onSet,
  onReset,
}: {
  view: KeymapView;
  action: KeymapAction;
  mac: boolean;
  recording: boolean;
  onRecord: (on: boolean) => void;
  onSet: (keys: string[]) => void;
  onReset: () => void;
}) {
  const { t } = useTranslation();
  const clashing = conflicting(view, action.id);
  return (
    <div className="border-b border-border py-2 last:border-b-0">
      <div className="flex items-center gap-3">
        <div className="min-w-0 flex-1">
          <div className="flex items-center gap-2 text-[13px] text-fg">
            <span className="truncate">{action.text}</span>
            {action.customized && <span aria-label={t("keymap.modified")} className="size-1.5 shrink-0 rounded-full bg-primary" />}
          </div>
          {action.location && <p className="truncate text-xs text-fg-subtle">{action.location}</p>}
        </div>
        <div className="flex shrink-0 flex-wrap items-center justify-end gap-1">
          {action.keybindings.map((keys) => (
            <span
              key={keys}
              title={clashing.has(keys) ? t("keymap.conflict") : undefined}
              className={cn(
                "inline-flex items-center gap-0.5 rounded-control pl-1",
                clashing.has(keys) ? "bg-warning-soft" : "bg-transparent",
              )}
            >
              {clashing.has(keys) && <TriangleAlert size={12} className="text-warning" />}
              <Kbd keys={keystrokes(keys, mac)} />
              <IconButton
                size="sm"
                label={t("keymap.remove", { keys: formatKeybinding(keys, mac) })}
                icon={<X size={12} />}
                onClick={() => onSet(action.keybindings.filter((other) => other !== keys))}
              />
            </span>
          ))}
          <IconButton size="sm" label={t("keymap.addFor", { action: nameOf(view.actions, action) })} icon={<Plus size={13} />} onClick={() => onRecord(!recording)} active={recording} />
          <IconButton size="sm" label={t("keymap.reset")} icon={<RotateCcw size={13} />} disabled={!action.customized} onClick={onReset} />
        </div>
      </div>
      {recording && (
        <Recorder
          view={view}
          action={action}
          mac={mac}
          onCancel={() => onRecord(false)}
          onSave={(sequence) => {
            onRecord(false);
            onSet([...action.keybindings, sequence]);
          }}
        />
      )}
    </div>
  );
}

/** Every action that runs a command, its keys, and where keys clash. */
export function KeymapPage() {
  const { t } = useTranslation();
  const mac = boot().os === "macos";
  const [view, setView] = useState<KeymapView | null>(null);
  const [query, setQuery] = useState("");
  const [recording, setRecording] = useState<string | null>(null);

  const asked = useRef(0);
  const load = useCallback(async () => {
    const own = ++asked.current;
    try {
      const found = await call<KeymapView>("keymap/get");
      // An answer from before the last change may come after the one that follows it.
      if (own === asked.current) setView(found);
    } catch (reason) {
      toast({ title: errorText(reason), tone: "danger" });
    }
  }, []);

  useEffect(() => {
    void load();
    // Keymap edits, here or in another window, show as menu changes.
    return follow("menus/changed", () => void load());
  }, [load]);

  const change = async (method: string, params: unknown) => {
    try {
      await call(method, params);
    } catch (reason) {
      toast({ title: errorText(reason), tone: "danger" });
    }
    await load();
  };

  const shown = useMemo(() => (view ? filterActions(view.actions, query, mac) : []), [view, query, mac]);
  const texts = useMemo(() => new Map(view?.actions.map((action) => [action.id, nameOf(view.actions, action)]) ?? []), [view]);

  if (!view) {
    return (
      <div className="flex h-full items-center justify-center">
        <Spinner className="size-4" />
      </div>
    );
  }
  return (
    <div className="py-2">
      <div className="flex items-center gap-2 py-2">
        <h3 className="flex-1 text-sm font-semibold text-fg">{t("keymap.title")}</h3>
        <SchemeSelect value={view.scheme} disabled={false} onChange={(value) => void change("settings/set", { key: "appearance.keymap", value })} />
        <Button size="sm" variant="ghost" disabled={!view.actions.some((action) => action.customized)} onClick={() => void change("keymap/reset", {})}>
          <RotateCcw size={13} /> {t("keymap.resetAll")}
        </Button>
      </div>
      <Input value={query} onValueChange={setQuery} placeholder={t("keymap.search")} leading={<Search size={13} />} />
      {view.conflicts.length > 0 && (
        <div role="status" className="mt-2 rounded-control bg-warning-soft p-2 text-xs text-fg">
          <p className="flex items-center gap-1 font-medium text-warning">
            <TriangleAlert size={12} /> {t("keymap.conflicts", { count: view.conflicts.length })}
          </p>
          <ul className="mt-1 space-y-0.5">
            {view.conflicts.map((conflict) => (
              <li key={conflict.sequence} className="flex flex-wrap items-center gap-1">
                <Kbd keys={keystrokes(conflict.sequence, mac)} />
                {conflict.actions.map((id) => texts.get(id) ?? id).join(", ")}
              </li>
            ))}
          </ul>
        </div>
      )}
      <div className="mt-1">
        {shown.length === 0 ? (
          <p className="py-6 text-[13px] text-fg-muted">{t("keymap.nothing")}</p>
        ) : (
          shown.map((action) => (
            <ActionRow
              key={action.id}
              view={view}
              action={action}
              mac={mac}
              recording={recording === action.id}
              onRecord={(on) => setRecording(on ? action.id : null)}
              onSet={(keys) => void change("keymap/set", { action: action.id, keybindings: keys })}
              onReset={() => void change("keymap/reset", { action: action.id })}
            />
          ))
        )}
      </div>
    </div>
  );
}
