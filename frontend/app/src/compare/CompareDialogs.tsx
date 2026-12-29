import { Button, Modal, Textarea, toast } from "@devforge/ui";
import { ItemIcon } from "@devforge/plugin-ui";
import { FolderOpen } from "lucide-react";
import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";

import { core } from "../dfp.ts";
import { errorText } from "../errors.ts";
import { decorationClass, decorationOf } from "../files/decorationIndex.ts";
import { useDecorations } from "../files/decorations.ts";
import { FilterPopup } from "../search/FilterPopup.tsx";
import { FolderCompare } from "./FolderCompare.tsx";
import { closeCompare, compareTo, compareToPicked, compareToText, useCompare, type Candidate } from "./store.ts";

/** Asks what a file is compared with. */
export function CompareDialogs() {
  const asking = useCompare((state) => state.asking);
  return (
    <>
      <FolderCompare />
      {asking === "file" ? <FilePicker /> : <PasteDialog open={asking === "text"} />}
    </>
  );
}

function FilePicker() {
  const { t } = useTranslation();
  const { base, recent } = useCompare();
  const marks = useDecorations((state) => state.index);
  const [query, setQuery] = useState("");
  const [found, setFound] = useState<Candidate[]>([]);
  const files = query.trim() ? found : recent;

  useEffect(() => {
    if (!query.trim()) return setFound([]);
    const abort = new AbortController();
    const search = async () => {
      const client = await core();
      const hits = await client?.request<{ title: string; detail: string; data: { path: string } }[] | null>("search/query", { query, category: "file", limit: 50 }, { signal: abort.signal });
      if (!abort.signal.aborted) setFound((hits ?? []).map((hit) => ({ path: hit.data.path, name: hit.title, folder: hit.detail })).filter((file) => file.path !== base?.path));
    };
    search().catch((reason: unknown) => {
      if (!abort.signal.aborted) toast({ title: errorText(reason), tone: "danger" });
    });
    return () => abort.abort();
  }, [query, base]);

  return (
    <FilterPopup
      title={t("compare.with", { name: base?.name })}
      filter={t("compare.filter")}
      query={query}
      onQuery={setQuery}
      empty=""
      rows={[
        ...files.map(({ path, name, folder }) => ({ key: path, icon: <ItemIcon name="file-text" file={name} />, name, detail: folder, className: decorationClass(decorationOf(marks, path)) })),
        { key: "", icon: <FolderOpen size={14} />, name: t("compare.other") },
      ]}
      onChoose={(index) => {
        const file = files[index];
        void (file ? compareTo(file.path) : compareToPicked());
      }}
      onClose={closeCompare}
    />
  );
}

/** Where the page may not read the clipboard, the user pastes it. */
function PasteDialog({ open }: { open: boolean }) {
  const { t } = useTranslation();
  const [text, setText] = useState("");
  useEffect(() => setText(""), [open]);
  return (
    <Modal
      open={open}
      onOpenChange={(next) => !next && closeCompare()}
      title={t("compare.withClipboard")}
      closeLabel={t("common.close")}
      footer={
        <>
          <Button onClick={closeCompare}>{t("common.cancel")}</Button>
          <Button variant="primary" onClick={() => compareToText(text)}>
            {t("compare.run")}
          </Button>
        </>
      }
    >
      <Textarea aria-label={t("compare.paste")} placeholder={t("compare.paste")} value={text} onValueChange={setText} rows={12} className="font-mono text-xs" />
    </Modal>
  );
}
