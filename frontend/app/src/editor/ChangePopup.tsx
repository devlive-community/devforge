import { Button } from "@devforge/ui";
import { useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { create } from "zustand";

/** A change of the editor's text since its base, as the popup shows it. */
export interface ShownChange {
  /** What the text is compared with, as its tracker names it. */
  title: string;
  /** The base's lines the change replaced; none when lines were added. */
  lines: string[];
  /** Where the mark clicked is on screen. */
  anchor: DOMRect;
  rollback: () => void;
  /** Stages the change; left out when the tracker does not stage. */
  stage?: (() => Promise<void>) | undefined;
}

const useChangePopup = create<{ shown: ShownChange | null }>()(() => ({ shown: null }));

/** Shows `change` beside its mark. */
export function showChange(change: ShownChange): void {
  useChangePopup.setState({ shown: change });
}

/** Closes the popup, if it is open. */
export function closeChange(): void {
  useChangePopup.setState({ shown: null });
}

const WIDTH = 520;

/** A change's lines as the base had them, with a button putting them back and one staging the
 * change. */
export function ChangePopup() {
  const { t } = useTranslation();
  const shown = useChangePopup((state) => state.shown);
  const box = useRef<HTMLDivElement>(null);
  const [staging, setStaging] = useState(false);

  useEffect(() => {
    if (!shown) return;
    setStaging(false);
    const onKey = (event: KeyboardEvent) => event.key === "Escape" && closeChange();
    const onDown = (event: PointerEvent) => {
      if (box.current && !box.current.contains(event.target as Node)) closeChange();
    };
    window.addEventListener("keydown", onKey);
    window.addEventListener("pointerdown", onDown, true);
    return () => {
      window.removeEventListener("keydown", onKey);
      window.removeEventListener("pointerdown", onDown, true);
    };
  }, [shown]);

  if (!shown) return null;
  const left = Math.max(8, Math.min(shown.anchor.right + 4, window.innerWidth - WIDTH - 8));
  const top = Math.max(8, Math.min(shown.anchor.top, window.innerHeight - 240));
  return (
    <div
      ref={box}
      role="dialog"
      aria-label={shown.title}
      style={{ left, top, width: WIDTH }}
      className="fixed z-dropdown flex max-h-[50vh] animate-fade-in flex-col overflow-hidden rounded-popover bg-elevated shadow-popover"
    >
      <div className="flex h-8 shrink-0 items-center gap-1 px-2 text-xs text-fg-muted">
        <span className="min-w-0 flex-1 truncate">{shown.title}</span>
        {shown.stage && (
          <Button
            size="sm"
            variant="ghost"
            loading={staging}
            onClick={() => {
              setStaging(true);
              void shown.stage!().finally(closeChange);
            }}
          >
            {t("editor.changes.stage")}
          </Button>
        )}
        <Button
          size="sm"
          variant="ghost"
          onClick={() => {
            shown.rollback();
            closeChange();
          }}
        >
          {t("editor.changes.rollback")}
        </Button>
      </div>
      <div className="min-h-0 overflow-auto border-t border-border">
        {shown.lines.length === 0 ? (
          <p className="px-3 py-2 text-xs text-fg-subtle">{t("editor.changes.added")}</p>
        ) : (
          <pre className="bg-danger-soft px-3 py-1.5 font-mono text-xs leading-relaxed text-fg">{shown.lines.join("\n")}</pre>
        )}
      </div>
    </div>
  );
}
