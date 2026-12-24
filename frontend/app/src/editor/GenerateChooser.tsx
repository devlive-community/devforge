import { Button, Checkbox, cn } from "@devforge/ui";
import { Check } from "lucide-react";
import { useEffect, useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { create } from "zustand";

import { pluginText } from "../i18n.ts";
import {
  allState,
  chosenIds,
  initialSelection,
  memberRows,
  type GenerateAction,
  type GenerateMember,
} from "./generateRows.ts";

/** What the user chose: an action, and the ids of the members picked for it. */
export interface Generation {
  action: GenerateAction;
  members: string[];
}

type Stage =
  | { kind: "list"; title: string; rows: string[] }
  | { kind: "actions"; plugin: string; actions: GenerateAction[] }
  | { kind: "members"; plugin: string; action: GenerateAction };

interface ChooserState {
  stage: Stage | null;
  done: ((choice: Generation | null) => void) | null;
  /** What a plain list answers. */
  picked: ((index: number | null) => void) | null;
}

const useChooser = create<ChooserState>()(() => ({ stage: null, done: null, picked: null }));

/** Lets the user pick one of `rows`; its index, or `null` when the user closed the list. */
export function chooseRow(title: string, rows: string[]): Promise<number | null> {
  finish(null);
  return new Promise((resolve) => {
    useChooser.setState({ stage: { kind: "list", title, rows }, picked: resolve });
  });
}

/**
 * Lets the user pick one of `actions` of `plugin`'s generator, then the members for it when
 * it has some; `null` when the user closed it.
 */
export function chooseGeneration(plugin: string, actions: GenerateAction[]): Promise<Generation | null> {
  finish(null);
  return new Promise((resolve) => {
    useChooser.setState({ stage: { kind: "actions", plugin, actions }, done: resolve });
  });
}

function finish(choice: Generation | null, row: number | null = null) {
  const { done, picked } = useChooser.getState();
  useChooser.setState({ stage: null, done: null, picked: null });
  done?.(choice);
  picked?.(row);
}

function pick(plugin: string, action: GenerateAction) {
  if (action.members && action.members.length > 0) {
    useChooser.setState({ stage: { kind: "members", plugin, action } });
  } else {
    finish({ action, members: [] });
  }
}

/**
 * What an editor command offers at the cursor: what the file's generator can generate, or the
 * templates that can surround the selection.
 */
export function GenerateChooser() {
  const { t } = useTranslation();
  const stage = useChooser((state) => state.stage);
  if (!stage) return null;
  return (
    <div
      className="fixed inset-0 z-modal flex justify-center bg-overlay pt-[12vh]"
      onPointerDown={(event) => event.target === event.currentTarget && finish(null)}
    >
      {stage.kind === "list" ? (
        <RowList title={stage.title} rows={stage.rows} onPick={(index) => finish(null, index)} />
      ) : stage.kind === "actions" ? (
        <RowList
          title={t("editor.generate.title")}
          rows={stage.actions.map((action) => pluginText(stage.plugin, action.title))}
          onPick={(index) => {
            const action = stage.actions[index];
            if (action) pick(stage.plugin, action);
          }}
        />
      ) : (
        <MemberList key={stage.action.id} title={pluginText(stage.plugin, stage.action.title)} action={stage.action} />
      )}
    </div>
  );
}

function RowList({ title, rows, onPick }: { title: string; rows: string[]; onPick: (index: number) => void }) {
  const [active, setActive] = useState(0);
  const list = useRef<HTMLUListElement>(null);

  useEffect(() => {
    requestAnimationFrame(() => list.current?.focus());
  }, []);
  useEffect(() => {
    list.current?.children[active]?.scrollIntoView({ block: "nearest" });
  }, [active]);

  return (
    <div role="dialog" aria-label={title} className="flex h-fit max-h-[60vh] w-[320px] max-w-[90vw] animate-pop-in flex-col overflow-hidden rounded-popover bg-elevated shadow-modal">
      <div className="flex h-9 shrink-0 items-center px-3 text-[13px] font-medium text-fg">{title}</div>
      <ul
        ref={list}
        role="listbox"
        tabIndex={0}
        aria-label={title}
        aria-activedescendant={`generate-${active}`}
        onKeyDown={(event) => {
          if (event.key === "Escape") finish(null);
          else if (event.key === "ArrowDown") setActive((i) => Math.min(rows.length - 1, i + 1));
          else if (event.key === "ArrowUp") setActive((i) => Math.max(0, i - 1));
          else if (event.key === "Enter") {
            onPick(active);
          } else return;
          event.preventDefault();
        }}
        className="min-h-0 flex-1 overflow-auto border-t border-border p-1 outline-none"
      >
        {rows.map((row, index) => (
          <li
            key={index}
            id={`generate-${index}`}
            role="option"
            aria-selected={index === active}
            onPointerMove={() => setActive(index)}
            onClick={() => onPick(index)}
            className={cn("flex h-7 cursor-default items-center rounded-control px-2 text-[13px] text-fg", index === active && "bg-primary-soft")}
          >
            {row}
          </li>
        ))}
      </ul>
    </div>
  );
}

function MemberList({ title, action }: { title: string; action: GenerateAction }) {
  const { t } = useTranslation();
  const members = useMemo<GenerateMember[]>(() => action.members ?? [], [action]);
  const rows = useMemo(() => memberRows(members), [members]);
  const order = useMemo(() => rows.flatMap((row) => (row.kind === "member" ? [row.member] : [])), [rows]);
  const [selected, setSelected] = useState(() => initialSelection(members));
  const [active, setActive] = useState(0);
  const list = useRef<HTMLDivElement>(null);

  useEffect(() => {
    requestAnimationFrame(() => list.current?.focus());
  }, []);
  useEffect(() => {
    list.current?.querySelector(`[data-member="${active}"]`)?.scrollIntoView({ block: "nearest" });
  }, [active]);

  const toggle = (id: string) =>
    setSelected((now) => {
      const next = new Set(now);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });
  const all = allState(selected, members);
  const accept = () => finish({ action, members: chosenIds(selected, rows) });

  let index = -1;
  return (
    <div role="dialog" aria-label={title} className="flex h-fit max-h-[70vh] w-[520px] max-w-[90vw] animate-pop-in flex-col overflow-hidden rounded-popover bg-elevated shadow-modal">
      <div className="flex h-10 shrink-0 items-center justify-between gap-3 px-3">
        <span className="text-[13px] font-medium text-fg">{title}</span>
        <Checkbox
          checked={all}
          label={t("editor.generate.selectAll")}
          onCheckedChange={(on) => setSelected(on ? new Set(members.map((member) => member.id)) : new Set())}
        />
      </div>
      <div
        ref={list}
        role="listbox"
        aria-multiselectable
        tabIndex={0}
        aria-label={title}
        aria-activedescendant={`generate-member-${active}`}
        onKeyDown={(event) => {
          if (event.key === "Escape") finish(null);
          else if (event.key === "ArrowDown") setActive((i) => Math.min(order.length - 1, i + 1));
          else if (event.key === "ArrowUp") setActive((i) => Math.max(0, i - 1));
          else if (event.key === " ") {
            const member = order[active];
            if (member) toggle(member.id);
          } else if (event.key === "Enter") accept();
          else return;
          event.preventDefault();
        }}
        className="min-h-0 flex-1 overflow-auto border-y border-border p-1 outline-none"
      >
        {rows.map((row) => {
          if (row.kind === "group") {
            return (
              <div key={`group:${row.label}`} className="flex h-7 items-center px-2 pt-1 text-xs font-medium text-fg-muted">
                {row.label}
              </div>
            );
          }
          index += 1;
          const at = index;
          const on = selected.has(row.member.id);
          return (
            <div
              key={row.member.id}
              id={`generate-member-${at}`}
              data-member={at}
              role="option"
              aria-selected={on}
              onPointerMove={() => setActive(at)}
              onClick={() => toggle(row.member.id)}
              className={cn("flex h-7 cursor-default items-center gap-2 rounded-control px-2 text-[13px] text-fg", at === active && "bg-primary-soft")}
            >
              <span className={cn("inline-flex size-4 shrink-0 items-center justify-center rounded-[4px] border", on ? "border-primary bg-primary" : "border-border-strong bg-surface")}>
                {on && <Check size={12} strokeWidth={3} className="text-fg-on-primary" />}
              </span>
              <span className="min-w-0 truncate font-mono text-xs">{row.member.label}</span>
              {row.member.detail && <span className="min-w-0 flex-1 truncate font-mono text-xs text-fg-muted">{row.member.detail}</span>}
            </div>
          );
        })}
      </div>
      <div className="flex shrink-0 justify-end gap-2 px-3 py-2">
        <Button size="sm" onClick={() => finish(null)}>
          {t("editor.generate.cancel")}
        </Button>
        <Button size="sm" variant="primary" onClick={accept}>
          {t("editor.generate.ok")}
        </Button>
      </div>
    </div>
  );
}
