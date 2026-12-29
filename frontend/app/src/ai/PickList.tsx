// A button that opens a list to choose from, with a field that narrows it. What is listed is
// asked for first: the list is complete when it shows.

import { Input, Popover, cn } from "@devforge/ui";
import { useState, type KeyboardEvent, type ReactElement } from "react";

export interface Pick {
  id: string;
  title: string;
  detail?: string | undefined;
  selected?: boolean;
}

interface Words {
  label: string;
  search: string;
  /** Said when there is nothing to choose, and when nothing has the words. */
  none: string;
  unmatched: string;
}

interface PickListProps extends Words {
  /** What there is to choose; undefined when that could not be found out. */
  load: () => Promise<Pick[] | undefined>;
  onPick: (id: string) => void;
  /** The button, which knows whether the list is on its way. */
  children: (loading: boolean) => ReactElement<Record<string, unknown>>;
}

export function PickList({ load, onPick, children, ...words }: PickListProps) {
  const [items, setItems] = useState<Pick[] | null>(null);
  const [loading, setLoading] = useState(false);
  const change = async (open: boolean) => {
    if (!open) return setItems(null);
    if (loading) return;
    setLoading(true);
    try {
      setItems((await load()) ?? null);
    } finally {
      setLoading(false);
    }
  };
  return (
    <Popover
      label={words.label}
      open={items !== null}
      onOpenChange={(open) => void change(open)}
      content={
        <Choice
          {...words}
          items={items ?? []}
          onPick={(id) => {
            setItems(null);
            onPick(id);
          }}
        />
      }
    >
      {children(loading)}
    </Popover>
  );
}

function Choice({ items, label, search, none, unmatched, onPick }: Words & { items: Pick[]; onPick: (id: string) => void }) {
  const [query, setQuery] = useState("");
  const [active, setActive] = useState(() => Math.max(0, items.findIndex((item) => item.selected)));
  const words = query.toLowerCase().split(/\s+/).filter(Boolean);
  const rows = items.filter(({ title, detail }) => words.every((word) => `${title} ${detail ?? ""}`.toLowerCase().includes(word)));
  const at = Math.min(active, Math.max(0, rows.length - 1));
  const onKey = (event: KeyboardEvent) => {
    if (event.nativeEvent.isComposing || !rows.length) return;
    const row = rows[at];
    if (event.key === "ArrowDown") setActive((at + 1) % rows.length);
    else if (event.key === "ArrowUp") setActive((at + rows.length - 1) % rows.length);
    else if (event.key === "Enter" && row) onPick(row.id);
    else return;
    event.preventDefault();
  };
  return (
    <div className="flex h-80 w-80 flex-col gap-2 p-2">
      <Input
        autoFocus
        size="sm"
        aria-label={search}
        placeholder={search}
        value={query}
        onValueChange={(text) => {
          setQuery(text);
          setActive(0);
        }}
        onKeyDown={onKey}
      />
      {rows.length ? (
        <ul role="listbox" aria-label={label} className="min-h-0 flex-1 overflow-auto">
          {rows.map((row, i) => (
            <li
              key={row.id}
              role="option"
              aria-label={row.title}
              aria-selected={row.selected ?? false}
              ref={i === at ? (item) => item?.scrollIntoView({ block: "nearest" }) : undefined}
              onClick={() => onPick(row.id)}
              className={cn("cursor-pointer rounded-control px-2 py-1.5 text-xs hover:bg-hover", i === at && "bg-active")}
            >
              <p className={cn("truncate", row.selected ? "text-primary" : "text-fg")} title={row.title}>
                {row.title}
              </p>
              {row.detail ? (
                <p className="truncate text-[11px] text-fg-muted" title={row.detail}>
                  {row.detail}
                </p>
              ) : null}
            </li>
          ))}
        </ul>
      ) : (
        <p className="px-2 py-1 text-xs text-fg-muted">{items.length ? unmatched : none}</p>
      )}
    </div>
  );
}
