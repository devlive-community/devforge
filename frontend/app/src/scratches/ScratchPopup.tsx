import { toast } from "@devforge/ui";
import { ItemIcon } from "@devforge/plugin-ui";
import { useState } from "react";
import { useTranslation } from "react-i18next";

import { openFile } from "../editor/store.ts";
import { errorText } from "../errors.ts";
import { useDeclaredLanguages } from "../languages.ts";
import { FilterPopup } from "../search/FilterPopup.tsx";
import { closeScratches, createScratch, deleteScratch, useScratches } from "./store.ts";
import { scratchTypes } from "./types.ts";

/** Makes a scratch file, or lists those there are. */
export function ScratchPopup() {
  const open = useScratches((state) => state.open);
  if (open === "new") return <NewScratch />;
  return open === "list" ? <ScratchList /> : null;
}

function NewScratch() {
  const { t } = useTranslation();
  const [query, setQuery] = useState("");
  const languages = useDeclaredLanguages();
  // Complete from its first frame.
  if (!languages) return null;
  const types = scratchTypes(query, languages);
  return (
    <FilterPopup
      title={t("scratches.new")}
      filter={t("scratches.type")}
      query={query}
      onQuery={setQuery}
      empty={t("scratches.noType")}
      rows={types.map(({ extension, name }) => ({ key: extension, icon: <ItemIcon name="file" file={`a.${extension}`} />, name, detail: `.${extension}` }))}
      onChoose={(index) => {
        const type = types[index];
        if (type) void createScratch(type.extension);
      }}
      onClose={closeScratches}
    />
  );
}

function ScratchList() {
  const { t } = useTranslation();
  const files = useScratches((state) => state.files);
  const [query, setQuery] = useState("");
  const wanted = query.trim().toLowerCase();
  const shown = files.filter(({ name, preview }) => `${name}\n${preview}`.toLowerCase().includes(wanted));
  return (
    <FilterPopup
      title={t("scratches.title")}
      filter={t("scratches.filter")}
      query={query}
      onQuery={setQuery}
      empty={t(files.length > 0 ? "scratches.noMatch" : "scratches.none")}
      rows={shown.map(({ path, name, preview }) => ({ key: path, icon: <ItemIcon name="file-text" file={name} />, name, detail: preview }))}
      onChoose={(index) => {
        const file = shown[index];
        if (!file) return;
        closeScratches();
        openFile(file.path).catch((reason: unknown) => toast({ title: errorText(reason), tone: "danger" }));
      }}
      onClose={closeScratches}
      remove={{
        label: t("scratches.delete"),
        run: (index) => {
          const file = shown[index];
          if (file) void deleteScratch(file.path);
        },
      }}
    />
  );
}
