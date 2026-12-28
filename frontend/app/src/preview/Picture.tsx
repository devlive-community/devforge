// A picture that can be made larger and smaller: fitted into the room it has, until the user
// asks for a size.

import { IconButton } from "@devforge/ui";
import { Maximize, ZoomIn, ZoomOut } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";

const [LEAST, MOST, STEP] = [0.05, 32, 1.25];
/** Light and dark squares, so what is transparent can be told. */
export const SQUARES = {
  backgroundImage: "repeating-conic-gradient(var(--df-active) 0 25%, transparent 0 50%)",
  backgroundSize: "16px 16px",
};

/** How large the picture `base64` writes is, for people. */
export const pictureSize = (base64: string) => {
  const bytes = (base64.length * 3) / 4;
  return bytes < 1024 * 1024 ? `${Math.max(1, Math.round(bytes / 1024))} KB` : `${(bytes / 1024 / 1024).toFixed(1)} MB`;
};

/** `plain` is without the squares that tell what is transparent. */
export function Picture({ url, name, detail, plain = false }: { url: string; name: string; detail?: string; plain?: boolean }) {
  const { t } = useTranslation();
  const room = useRef<HTMLDivElement>(null);
  const [size, setSize] = useState<{ width: number; height: number } | null>(null);
  /** Null while it is fitted. */
  const [scale, setScale] = useState<number | null>(null);
  const [fitted, setFitted] = useState(1);

  useEffect(() => {
    const element = room.current;
    if (!element || !size) return;
    const fit = () => {
      if (element.clientWidth === 0) return;
      setFitted(Math.min(1, (element.clientWidth - 32) / size.width, (element.clientHeight - 32) / size.height));
    };
    fit();
    const watch = new ResizeObserver(fit);
    watch.observe(element);
    return () => watch.disconnect();
  }, [size]);

  const now = scale ?? fitted;
  const zoom = (by: number) => setScale(Math.min(MOST, Math.max(LEAST, now * by)));
  useEffect(() => {
    const element = room.current;
    if (!element) return;
    // Not passive, so the page does not zoom or scroll as well.
    const wheel = (event: WheelEvent) => {
      if (!event.ctrlKey && !event.metaKey) return;
      event.preventDefault();
      setScale((s) => Math.min(MOST, Math.max(LEAST, (s ?? fitted) * Math.exp(-event.deltaY / 200))));
    };
    element.addEventListener("wheel", wheel, { passive: false });
    return () => element.removeEventListener("wheel", wheel);
  }, [fitted]);

  return (
    <div className="flex min-h-0 min-w-0 flex-1 flex-col bg-bg">
      <div className="flex h-9 shrink-0 items-center gap-1 border-b border-border bg-surface px-2 text-xs text-fg-muted">
        <IconButton size="sm" label={t("editor.picture.smaller")} icon={<ZoomOut size={15} />} onClick={() => zoom(1 / STEP)} />
        <button type="button" title={t("editor.picture.actual")} onClick={() => setScale(1)} className="w-12 cursor-default rounded-control py-1 text-center text-fg tabular-nums outline-none hover:bg-hover focus-visible:ring-2 focus-visible:ring-ring">
          {Math.round(now * 100)}%
        </button>
        <IconButton size="sm" label={t("editor.picture.larger")} icon={<ZoomIn size={15} />} onClick={() => zoom(STEP)} />
        <IconButton size="sm" label={t("editor.picture.fit")} icon={<Maximize size={15} />} aria-pressed={scale === null} onClick={() => setScale(null)} />
        <span className="ml-2 truncate">
          {size && `${size.width} × ${size.height}`}
          {detail && ` · ${detail}`}
        </span>
      </div>
      <div ref={room} className="flex min-h-0 flex-1 overflow-auto p-4">
        <img
          src={url}
          alt={name}
          draggable={false}
          onLoad={({ currentTarget: image }) => setSize({ width: image.naturalWidth || 300, height: image.naturalHeight || 150 })}
          style={{ ...(plain ? {} : SQUARES), ...(size ? { width: size.width * now, height: size.height * now } : { visibility: "hidden" }), imageRendering: now > 2 ? "pixelated" : "auto" }}
          className="m-auto max-w-none shrink-0"
        />
      </div>
    </div>
  );
}
