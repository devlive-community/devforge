// Another color for one in the editor's text, chosen beside it. What is chosen is written once a
// handle is let go, so each choice is one step to undo.

import { formatColor, parseColor, writeColor, type Color, type ColorForm, type FoundColor } from "@devforge/editor";
import { Button, ColorPicker, Input } from "@devforge/ui";
import { useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { create } from "zustand";

interface Picking {
  found: FoundColor;
  /** Where the swatch pressed is on screen. */
  anchor: DOMRect;
  /** Writes `text` over `old` at `from`; false when something else is there by now. */
  replace: (from: number, old: string, text: string) => boolean;
}

const useColorPopup = create<{ shown: Picking | null }>()(() => ({ shown: null }));

export const pickColor = (picking: Picking): void => useColorPopup.setState({ shown: picking });
export const closeColor = (): void => useColorPopup.setState({ shown: null });

const WIDTH = 240;
const HEIGHT = 290;
const FORMS: ColorForm[] = ["hex", "rgb", "hsl"];

function Popup({ found, anchor, replace }: Picking) {
  const { t } = useTranslation();
  const [color, setColor] = useState<Color>(found.color);
  const [text, setText] = useState(found.text);
  const written = useRef(found.text);
  const box = useRef<HTMLDivElement>(null);

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => event.key === "Escape" && closeColor();
    const onDown = (event: PointerEvent) => {
      if (box.current && !box.current.contains(event.target as Node)) closeColor();
    };
    window.addEventListener("keydown", onKey);
    window.addEventListener("pointerdown", onDown, true);
    return () => {
      window.removeEventListener("keydown", onKey);
      window.removeEventListener("pointerdown", onDown, true);
    };
  }, []);

  const write = (next: string) => {
    setText(next);
    if (next === written.current) return;
    if (!replace(found.from, written.current, next)) return closeColor();
    written.current = next;
  };
  const typed = () => {
    const given = parseColor(text);
    if (!given) return setText(written.current);
    setColor(given);
    write(text.trim());
  };
  // Android's way of writing has no other.
  const forms = !/^0x/i.test(found.text);
  const left = Math.max(8, Math.min(anchor.left, window.innerWidth - WIDTH - 8));
  const below = anchor.bottom + 6;
  const top = below + HEIGHT > window.innerHeight ? Math.max(8, anchor.top - HEIGHT - 6) : below;
  return (
    <div
      ref={box}
      role="dialog"
      aria-label={t("editor.color.title")}
      style={{ left, top, width: WIDTH }}
      className="fixed z-dropdown flex animate-fade-in flex-col gap-2.5 rounded-popover bg-elevated p-3 shadow-popover"
    >
      <ColorPicker
        value={color}
        onChange={(next) => {
          setColor(next);
          setText(writeColor(next, written.current));
        }}
        onCommit={(next) => write(writeColor(next, written.current))}
        labels={{ shade: t("editor.color.shade"), hue: t("editor.color.hue"), opacity: t("editor.color.opacity") }}
      />
      <Input
        aria-label={t("editor.color.text")}
        value={text}
        spellCheck={false}
        className="font-mono"
        onChange={(event) => setText(event.target.value)}
        onBlur={typed}
        onKeyDown={(event) => event.key === "Enter" && typed()}
      />
      {forms && (
        <div className="flex gap-1">
          {FORMS.map((form) => (
            <Button key={form} size="sm" variant="ghost" className="flex-1" onClick={() => write(formatColor(color, form))}>
              {form.toUpperCase()}
            </Button>
          ))}
        </div>
      )}
    </div>
  );
}

export function ColorPopup() {
  const shown = useColorPopup((state) => state.shown);
  return shown && <Popup key={`${shown.found.from}:${shown.found.text}`} {...shown} />;
}
