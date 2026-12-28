// How the file in front is stored, in the status bar: its encoding and line separators, and the
// panels that read it as another encoding or convert it.
import type { DocumentInfo, TextFormat } from "@devforge/editor";
import { Input, Popover, ScrollArea, Tabs, cn } from "@devforge/ui";
import { Check, TriangleAlert } from "lucide-react";
import { useState } from "react";
import { useTranslation } from "react-i18next";

import { SEPARATORS, matching } from "./fileFormats.ts";
import { activeTab, isPictureTab } from "./layout.ts";
import { request, useEditor } from "./store.ts";

const entry =
  "flex h-5 shrink-0 cursor-default items-center gap-1 rounded-control px-1.5 text-fg-muted outline-none hover:bg-hover focus-visible:ring-2 focus-visible:ring-ring";

function Choice({ label, note, chosen, disabled, onClick }: { label: string; note?: string; chosen: boolean; disabled?: boolean; onClick: () => void }) {
  return (
    <li>
      <button
        type="button"
        aria-current={chosen}
        disabled={disabled}
        onClick={onClick}
        className={cn(
          "flex w-full cursor-default items-center gap-2 rounded-control px-2 py-1 text-left text-[13px] text-fg outline-none",
          disabled ? "opacity-50" : "hover:bg-hover focus-visible:bg-hover",
        )}
      >
        <span className="w-3.5 shrink-0">{chosen && <Check size={13} />}</span>
        <span className="flex-1 truncate">{label}</span>
        {note && <span className="shrink-0 text-xs text-fg-subtle">{note}</span>}
      </button>
    </li>
  );
}

function Encodings({ document, format, dirty, done }: { document: DocumentInfo; format: TextFormat; dirty: boolean; done: () => void }) {
  const { t } = useTranslation();
  const [way, setWay] = useState<"reopen" | "convert">("reopen");
  const [query, setQuery] = useState("");
  const found = matching(query);
  const blocked = way === "reopen" && dirty;
  const choose = (encoding: string) => {
    done();
    void request(way === "reopen" ? "document/reopen" : "document/convert", { id: document.id, encoding });
  };
  return (
    <div className="flex h-96 w-80 flex-col gap-2 p-2">
      <Tabs
        aria-label={t("fileFormat.choose")}
        value={way}
        onValueChange={setWay}
        items={[
          { value: "reopen", label: t("fileFormat.reopen") },
          { value: "convert", label: t("fileFormat.convert"), disabled: document.readonly },
        ]}
      />
      <p className={cn("px-1 text-xs", blocked ? "text-warning" : "text-fg-muted")}>
        {t(blocked ? "fileFormat.dirty" : way === "reopen" ? "fileFormat.reopenHint" : "fileFormat.convertHint")}
      </p>
      <Input aria-label={t("fileFormat.search")} placeholder={t("fileFormat.search")} value={query} onChange={(event) => setQuery(event.target.value)} />
      <ScrollArea className="min-h-0 flex-1">
        {found.length === 0 && <p className="px-2 py-4 text-center text-[13px] text-fg-muted">{t("fileFormat.none")}</p>}
        <ul>
          {found.map(({ name, script }) => (
            <Choice key={name} label={name} note={script} chosen={name === format.encoding} disabled={blocked} onClick={() => choose(name)} />
          ))}
        </ul>
      </ScrollArea>
    </div>
  );
}

function Separators({ document, format, done }: { document: DocumentInfo; format: TextFormat; done: () => void }) {
  const { t } = useTranslation();
  return (
    <div className="flex w-64 flex-col gap-1.5 p-2">
      <p className="px-1 text-xs text-fg-muted">{t("fileFormat.separatorHint")}</p>
      <ul>
        {SEPARATORS.map(({ value, name, systems }) => (
          <Choice
            key={value}
            label={name}
            note={systems}
            chosen={value === format.lineSeparator}
            disabled={document.readonly}
            onClick={() => {
              done();
              if (value !== format.lineSeparator) void request("document/convert", { id: document.id, lineSeparator: value });
            }}
          />
        ))}
      </ul>
    </div>
  );
}

/** The status bar entries of the file in front; none when it is not text. */
export function FileFormat() {
  const { t } = useTranslation();
  const tab = useEditor((state) => activeTab(state.layout));
  const dirty = useEditor((state) => (tab ? (state.dirty[tab.document.id] ?? tab.document.dirty) : false));
  const [open, setOpen] = useState<"encoding" | "separator" | null>(null);
  const format = tab?.document.format;
  if (!tab || !format || isPictureTab(tab)) return null;
  const { document } = tab;
  const done = () => setOpen(null);
  const separator = SEPARATORS.find(({ value }) => value === format.lineSeparator)?.name ?? "";
  const lossy = document.lossy ? t("fileFormat.lossy", { encoding: format.encoding }) : undefined;
  return (
    <>
      <Popover
        label={t("fileFormat.chooseSeparator")}
        placement="top-end"
        open={open === "separator"}
        onOpenChange={(next) => setOpen(next ? "separator" : null)}
        content={<Separators document={document} format={format} done={done} />}
      >
        <button type="button" className={entry} aria-label={t("fileFormat.lineSeparator", { separator })}>
          {separator}
        </button>
      </Popover>
      <Popover
        label={t("fileFormat.choose")}
        placement="top-end"
        open={open === "encoding"}
        onOpenChange={(next) => setOpen(next ? "encoding" : null)}
        content={
          <>
            {lossy && <p className="w-80 px-3 pt-2 text-xs text-warning">{lossy}</p>}
            <Encodings document={document} format={format} dirty={dirty} done={done} />
          </>
        }
      >
        <button type="button" className={entry} aria-label={t("fileFormat.encoding", { encoding: format.encoding })}>
          {lossy && <TriangleAlert size={12} className="text-warning" />}
          {format.encoding}
          {format.bom && ` ${t("fileFormat.bom")}`}
        </button>
      </Popover>
    </>
  );
}
