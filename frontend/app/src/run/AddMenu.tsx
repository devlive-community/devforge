import { IconButton, Popover, cn, popupItem, popupPanel } from "@devforge/ui";
import { Plus } from "lucide-react";
import { useState } from "react";

/** A plus button that offers `items`, the types of what can be added to a list. */
export function AddMenu({ label, items, onAdd }: { label: string; items: { id: string; title: string }[]; onAdd: (id: string) => void }) {
  const [open, setOpen] = useState(false);
  return (
    <Popover
      label={label}
      open={open}
      onOpenChange={setOpen}
      className={cn(popupPanel, "min-w-56 p-1")}
      content={
        <div role="menu">
          {items.map((item) => (
            <button
              key={item.id}
              type="button"
              role="menuitem"
              className={cn(popupItem, "w-full")}
              onClick={() => {
                setOpen(false);
                onAdd(item.id);
              }}
            >
              {item.title}
            </button>
          ))}
        </div>
      }
    >
      <IconButton size="sm" label={label} icon={<Plus size={14} />} />
    </Popover>
  );
}
