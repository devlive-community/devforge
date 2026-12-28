// The notifications shown since the window opened, from a bell in the status bar: what went
// away before it was read is read, copied or acted on here.
import { Button, IconButton, Popover, ScrollArea, cn, toastColors, toastIcons, toasts, type PastToast } from "@devforge/ui";
import { Bell, Check, Copy, X } from "lucide-react";
import { useRef, useState, useSyncExternalStore } from "react";
import { useTranslation } from "react-i18next";

const isProblem = (item: PastToast) => item.tone === "danger" || item.tone === "warning";

function Notice({ item, done }: { item: PastToast; done: () => void }) {
  const { t } = useTranslation();
  const words = useRef<HTMLDivElement>(null);
  const [copied, setCopied] = useState(false);
  const Icon = toastIcons[item.tone];
  const action = item.action?.lasting ? item.action : undefined;
  const copy = async () => {
    // As it reads, since a notification may be more than plain text.
    const lines = [...(words.current?.children ?? [])].map((line) => line.textContent ?? "");
    await navigator.clipboard.writeText(lines.join("\n"));
    setCopied(true);
  };
  return (
    <li className="flex gap-2 border-b border-border px-3 py-2 last:border-b-0">
      <Icon size={14} className={cn("mt-0.5 shrink-0", toastColors[item.tone])} />
      <div className="min-w-0 flex-1">
        <div ref={words} data-selectable className="[overflow-wrap:anywhere]">
          <div className="text-[13px] text-fg">{item.title}</div>
          {item.description && <div className="mt-0.5 text-xs text-fg-muted">{item.description}</div>}
        </div>
        <div className="mt-0.5 flex items-center gap-2 text-[11px] text-fg-subtle tabular-nums">
          <span>{new Date(item.at).toLocaleTimeString()}</span>
          {item.times > 1 && <span>{t("notices.times", { count: item.times })}</span>}
          {action && (
            <Button
              size="sm"
              variant="ghost"
              className="ml-auto text-primary hover:text-primary"
              onClick={() => {
                done();
                action.onClick();
              }}
            >
              {action.label}
            </Button>
          )}
        </div>
      </div>
      <div className="flex shrink-0 items-start">
        <IconButton size="sm" label={t(copied ? "notices.copied" : "notices.copy")} icon={copied ? <Check size={12} /> : <Copy size={12} />} onClick={() => void copy()} />
        <IconButton size="sm" label={t("notices.forget")} icon={<X size={12} />} onClick={() => toasts.forget(item.id)} />
      </div>
    </li>
  );
}

/** The bell of the status bar, marked while a problem was shown that the list was not opened for. */
export function Notices() {
  const { t } = useTranslation();
  const past = useSyncExternalStore(toasts.subscribe, toasts.past, toasts.past);
  const [open, setOpen] = useState(false);
  // The newest notification when the list was last open.
  const [seen, setSeen] = useState(0);
  const newest = past[0]?.id ?? 0;
  const unseen = open ? 0 : past.filter((item) => item.id > seen && isProblem(item)).length;
  const change = (next: boolean) => {
    setOpen(next);
    setSeen(newest);
  };
  return (
    <Popover
      label={t("notices.title")}
      placement="top-end"
      open={open}
      onOpenChange={change}
      content={
        <div className="flex h-96 w-96 flex-col">
          <header className="flex items-center justify-between gap-2 border-b border-border px-3 py-2">
            <h2 className="text-[13px] font-semibold text-fg">{t("notices.title")}</h2>
            <Button size="sm" variant="ghost" disabled={past.length === 0} onClick={() => toasts.forget()}>
              {t("notices.clear")}
            </Button>
          </header>
          {past.length === 0 ? (
            <p className="px-3 py-6 text-center text-[13px] text-fg-muted">{t("notices.none")}</p>
          ) : (
            <ScrollArea className="min-h-0 flex-1">
              <ul>
                {past.map((item) => (
                  <Notice key={item.id} item={item} done={() => change(false)} />
                ))}
              </ul>
            </ScrollArea>
          )}
        </div>
      }
    >
      <button
        type="button"
        aria-label={unseen > 0 ? t("notices.unseen", { count: unseen }) : t("notices.title")}
        className="relative flex h-5 shrink-0 cursor-default items-center rounded-control px-1.5 text-fg-muted outline-none hover:bg-hover focus-visible:ring-2 focus-visible:ring-ring"
      >
        <Bell size={13} />
        {unseen > 0 && <span className="absolute top-0.5 right-1 size-1.5 rounded-full bg-danger" />}
      </button>
    </Popover>
  );
}
