// Which tool windows have a button on the window's edges. The value is `{ "<window id>": bool }`
// for those the user chose; the others are as their plugins have them.

import { Checkbox } from "@devforge/ui";

import { pluginText } from "../i18n.ts";
import { ToolWindowIcon } from "../workbench/icons.tsx";
import { useWorkbench } from "../workbench/store.ts";
import { choicesOf, hasButton } from "../workbench/stripe.ts";

export function ToolWindowButtons({ value, disabled, onChange }: { value: unknown; disabled: boolean; onChange: (value: unknown) => void }) {
  const windows = useWorkbench((state) => state.toolWindows);
  const choices = choicesOf(value);
  return (
    <div className="grid grid-cols-2 gap-x-4 gap-y-1.5">
      {windows.map((window) => {
        const title = pluginText(window.plugin, window.title);
        return (
          <Checkbox
            key={window.id}
            checked={hasButton(window, choices)}
            disabled={disabled}
            onCheckedChange={(shown) => onChange({ ...choices, [window.id]: shown })}
            label={
              <span className="flex items-center gap-1.5">
                <span className="flex size-4 items-center justify-center text-fg-muted">
                  <ToolWindowIcon name={window.icon} title={title} />
                </span>
                {title}
              </span>
            }
          />
        );
      })}
    </div>
  );
}
