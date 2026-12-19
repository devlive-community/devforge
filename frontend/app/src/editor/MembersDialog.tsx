import { Button, Checkbox, Modal, Select } from "@devforge/ui";
import { useState } from "react";
import { useTranslation } from "react-i18next";
import { create } from "zustand";

/** A field or method of the class, as the language's service offers it. */
export interface MemberChoice {
  id: number;
  kind: string;
  name: string;
  canBeAbstract: boolean;
  selected: boolean;
}

/** The class at the cursor, its members and where they can go. */
export interface MembersSubject {
  up: boolean;
  class: string;
  members: MemberChoice[];
  /** Up: the classes to choose from. Down: every class the members go to. */
  targets: { class: string; interface: boolean }[];
}

/** The members to move, where, which methods get an abstract declaration, and whether to look
 * the changes over first. */
export interface MembersChoice {
  members: number[];
  target: string | null;
  abstract: number[];
  preview: boolean;
}

interface DialogState {
  asked: MembersSubject | null;
  done: ((choice: MembersChoice | null) => void) | null;
}

const useDialog = create<DialogState>()(() => ({ asked: null, done: null }));

/** Asks which members of `subject` to move; `null` when the user closed the dialog. */
export function askMembers(subject: MembersSubject): Promise<MembersChoice | null> {
  useDialog.getState().done?.(null);
  return new Promise((resolve) => useDialog.setState({ asked: subject, done: resolve }));
}

function finish(choice: MembersChoice | null) {
  const { done } = useDialog.getState();
  useDialog.setState({ asked: null, done: null });
  done?.(choice);
}

/** A class's simple name, nested ones with their outer classes. */
const simple = (binary: string) => (binary.split(".").pop() ?? binary).replaceAll("$", ".");

function Body({ subject }: { subject: MembersSubject }) {
  const { t } = useTranslation();
  const [chosen, setChosen] = useState<Set<number>>(() => new Set(subject.members.filter((m) => m.selected).map((m) => m.id)));
  const [abstracts, setAbstracts] = useState<Set<number>>(() => new Set());
  const [target, setTarget] = useState<string | null>(subject.up ? (subject.targets[0]?.class ?? null) : null);
  const toggle = (set: Set<number>, id: number, on: boolean) => {
    const next = new Set(set);
    if (on) next.add(id);
    else next.delete(id);
    return next;
  };
  const ready = chosen.size > 0 && (!subject.up || target !== null);
  const submit = (preview: boolean) =>
    ready &&
    finish({
      members: subject.members.filter((m) => chosen.has(m.id)).map((m) => m.id),
      target,
      abstract: subject.members.filter((m) => chosen.has(m.id) && abstracts.has(m.id)).map((m) => m.id),
      preview,
    });
  const anyAbstract = subject.members.some((m) => chosen.has(m.id) && abstracts.has(m.id));
  return (
    <form
      className="flex w-[520px] max-w-full flex-col gap-3 p-4"
      onSubmit={(event) => {
        event.preventDefault();
        submit(false);
      }}
    >
      {subject.up ? (
        <label className="flex flex-col gap-1 text-[13px]">
          {t("editor.members.into")}
          <Select
            value={target}
            onValueChange={setTarget}
            options={subject.targets.map((to) => ({ value: to.class, label: simple(to.class) }))}
            aria-label={t("editor.members.into")}
          />
        </label>
      ) : (
        <div className="text-[13px] text-fg-muted">
          {t("editor.members.to", { count: subject.targets.length, classes: subject.targets.map((to) => simple(to.class)).join(", ") })}
        </div>
      )}
      <div className="flex flex-col gap-1 text-[13px]">
        {t("editor.members.members")}
        <div className="flex max-h-72 flex-col gap-1 overflow-auto rounded-[4px] border border-border p-2">
          {subject.members.map((member) => (
            <div key={member.id} className="flex items-center gap-2">
              <Checkbox
                checked={chosen.has(member.id)}
                onCheckedChange={(on) => setChosen((set) => toggle(set, member.id, on))}
                label={<span className="font-mono">{member.name}</span>}
                className="min-w-0 flex-1"
              />
              {member.canBeAbstract && chosen.has(member.id) ? (
                <Checkbox
                  checked={abstracts.has(member.id)}
                  onCheckedChange={(on) => setAbstracts((set) => toggle(set, member.id, on))}
                  label={t("editor.members.abstract")}
                />
              ) : null}
            </div>
          ))}
        </div>
      </div>
      {anyAbstract ? <div className="text-[12px] text-fg-muted">{t(subject.up ? "editor.members.abstractUp" : "editor.members.abstractDown")}</div> : null}
      <div className="flex items-center justify-end gap-2">
        <Button variant="ghost" onClick={() => finish(null)}>
          {t("common.cancel")}
        </Button>
        <Button variant="secondary" disabled={!ready} onClick={() => submit(true)}>
          {t("editor.members.preview")}
        </Button>
        <Button variant="primary" type="submit" disabled={!ready}>
          {t("editor.members.apply")}
        </Button>
      </div>
    </form>
  );
}

/** Refactor > Pull Members Up / Push Members Down. */
export function MembersDialog() {
  const { t } = useTranslation();
  const asked = useDialog((state) => state.asked);
  const title = asked ? t(asked.up ? "editor.members.up" : "editor.members.down", { class: simple(asked.class) }) : "";
  return (
    <Modal open={asked !== null} onOpenChange={(next) => !next && finish(null)} title={title} closeLabel={t("common.close")}>
      {asked ? <Body key={`${asked.class}:${asked.up}`} subject={asked} /> : null}
    </Modal>
  );
}
