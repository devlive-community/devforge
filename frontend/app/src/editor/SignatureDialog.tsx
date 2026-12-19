import { Button, IconButton, Input, Modal } from "@devforge/ui";
import { ArrowDown, ArrowUp, Plus, X } from "lucide-react";
import { useState } from "react";
import { useTranslation } from "react-i18next";
import { create } from "zustand";

/** A method's signature as the language's service reads it. */
export interface MethodSignature {
  name: string;
  returnType: string;
  parameters: { name: string; type: string }[];
  /** How many declarations change with it. */
  methods: number;
}

/** A parameter of the new signature: `from` the index of the one it was, `null` when new. */
export interface NewParameter {
  name: string;
  type: string;
  from: number | null;
  default: string;
}

/** The signature asked for, and whether to look the changes over first. */
export interface SignatureChoice {
  signature: { name: string; returnType: string; parameters: NewParameter[] };
  preview: boolean;
}

interface DialogState {
  asked: MethodSignature | null;
  done: ((choice: SignatureChoice | null) => void) | null;
}

const useDialog = create<DialogState>()(() => ({ asked: null, done: null }));

/** Asks the new signature of `signature`; `null` when the user closed the dialog. */
export function askSignature(signature: MethodSignature): Promise<SignatureChoice | null> {
  useDialog.getState().done?.(null);
  return new Promise((resolve) => useDialog.setState({ asked: signature, done: resolve }));
}

function finish(choice: SignatureChoice | null) {
  const { done } = useDialog.getState();
  useDialog.setState({ asked: null, done: null });
  done?.(choice);
}

type Row = NewParameter & { key: number };

function Body({ signature }: { signature: MethodSignature }) {
  const { t } = useTranslation();
  const [name, setName] = useState(signature.name);
  const [returnType, setReturnType] = useState(signature.returnType);
  const [rows, setRows] = useState<Row[]>(() =>
    signature.parameters.map((p, index) => ({ key: index, name: p.name, type: p.type, from: index, default: "" })),
  );
  const [next, setNext] = useState(signature.parameters.length);
  const update = (key: number, change: Partial<NewParameter>) =>
    setRows((list) => list.map((row) => (row.key === key ? { ...row, ...change } : row)));
  const move = (index: number, by: number) =>
    setRows((list) => {
      const target = index + by;
      if (target < 0 || target >= list.length) return list;
      const copy = [...list];
      const [row] = copy.splice(index, 1);
      if (row) copy.splice(target, 0, row);
      return copy;
    });
  const add = () => {
    setRows((list) => [...list, { key: next, name: "", type: "", from: null, default: "" }]);
    setNext((n) => n + 1);
  };
  const ready =
    name.trim() !== "" && returnType.trim() !== "" && rows.every((row) => row.name.trim() !== "" && row.type.trim() !== "");
  const submit = (preview: boolean) =>
    ready &&
    finish({
      signature: {
        name: name.trim(),
        returnType: returnType.trim(),
        parameters: rows.map(({ key: _key, ...row }) => ({ ...row, name: row.name.trim(), type: row.type.trim() })),
      },
      preview,
    });
  const shown = `${returnType.trim()} ${name.trim()}(${rows.map((r) => `${r.type.trim()} ${r.name.trim()}`).join(", ")})`;
  return (
    <form
      className="flex w-[560px] max-w-full flex-col gap-3 p-4"
      onSubmit={(event) => {
        event.preventDefault();
        submit(false);
      }}
    >
      <div className="grid grid-cols-[1fr_1fr] gap-2">
        <label className="flex flex-col gap-1 text-[13px]">
          {t("editor.signature.returnType")}
          <Input value={returnType} onValueChange={setReturnType} className="font-mono" />
        </label>
        <label className="flex flex-col gap-1 text-[13px]">
          {t("editor.signature.name")}
          <Input value={name} onValueChange={setName} className="font-mono" />
        </label>
      </div>
      <div className="flex flex-col gap-1 text-[13px]">
        <div className="flex items-center justify-between">
          {t("editor.signature.parameters")}
          <Button variant="ghost" size="sm" onClick={add}>
            <Plus size={14} />
            {t("editor.signature.add")}
          </Button>
        </div>
        {rows.length === 0 ? <div className="text-fg-muted">{t("editor.signature.none")}</div> : null}
        {rows.map((row, index) => (
          <div key={row.key} className="flex items-center gap-1">
            <Input
              value={row.type}
              onValueChange={(type) => update(row.key, { type })}
              placeholder={t("editor.signature.type")}
              aria-label={t("editor.signature.type")}
              className="w-36 font-mono"
            />
            <Input
              value={row.name}
              onValueChange={(value) => update(row.key, { name: value })}
              placeholder={t("editor.signature.parameter")}
              aria-label={t("editor.signature.parameter")}
              className="w-32 font-mono"
            />
            {row.from === null ? (
              <Input
                value={row.default}
                onValueChange={(value) => update(row.key, { default: value })}
                placeholder={t("editor.signature.default")}
                aria-label={t("editor.signature.default")}
                className="min-w-0 flex-1 font-mono"
              />
            ) : (
              <div className="flex-1" />
            )}
            <IconButton size="sm" label={t("editor.signature.up")} icon={<ArrowUp size={12} />} onClick={() => move(index, -1)} disabled={index === 0} />
            <IconButton size="sm" label={t("editor.signature.down")} icon={<ArrowDown size={12} />} onClick={() => move(index, 1)} disabled={index === rows.length - 1} />
            <IconButton size="sm" label={t("editor.signature.remove")} icon={<X size={12} />} onClick={() => setRows((list) => list.filter((r) => r.key !== row.key))} />
          </div>
        ))}
      </div>
      <div className="truncate rounded-[4px] bg-hover px-2 py-1 font-mono text-[12px] text-fg-muted">{shown}</div>
      <div className="text-[12px] text-fg-muted">{t("editor.signature.methods", { count: signature.methods - 1 })}</div>
      <div className="flex items-center justify-end gap-2">
        <Button variant="ghost" onClick={() => finish(null)}>
          {t("common.cancel")}
        </Button>
        <Button variant="secondary" disabled={!ready} onClick={() => submit(true)}>
          {t("editor.signature.preview")}
        </Button>
        <Button variant="primary" type="submit" disabled={!ready}>
          {t("editor.signature.apply")}
        </Button>
      </div>
    </form>
  );
}

/** Refactor > Change Signature: the method's name, return type and parameters. */
export function SignatureDialog() {
  const { t } = useTranslation();
  const asked = useDialog((state) => state.asked);
  return (
    <Modal
      open={asked !== null}
      onOpenChange={(open) => !open && finish(null)}
      title={asked ? t("editor.signature.title", { name: asked.name }) : ""}
      closeLabel={t("common.close")}
    >
      {asked ? <Body key={asked.name} signature={asked} /> : null}
    </Modal>
  );
}
