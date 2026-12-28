// Two versions of a picture: beside each other, one uncovered over the other, one showing
// through the other, or only what differs between them.

import { IconButton, Tabs, cn } from "@devforge/ui";
import { Maximize, ZoomIn, ZoomOut } from "lucide-react";
import { useEffect, useRef, useState, type CSSProperties, type KeyboardEvent, type PointerEvent, type ReactNode } from "react";
import { useTranslation } from "react-i18next";

import { SQUARES, pictureSize } from "../preview/Picture.tsx";
import type { DiffPicture } from "./store.ts";

type Way = "beside" | "swipe" | "fade" | "difference";
const WAYS: Way[] = ["beside", "swipe", "fade", "difference"];
const [LEAST, MOST, STEP] = [0.05, 32, 1.5];

interface Size {
  width: number;
  height: number;
}

const urlOf = (picture: DiffPicture) => `data:${picture.type};base64,${picture.data}`;
const clamp = (value: number, least: number, most: number) => Math.min(Math.max(value, least), most);

/** The sizes of the pictures once they are read; null for one that cannot be shown. */
function useSizes(pictures: (DiffPicture | null)[]): (Size | null)[] | null {
  const [sizes, setSizes] = useState<(Size | null)[] | null>(null);
  const [left, right] = pictures;
  useEffect(() => {
    let live = true;
    const read = async (picture: DiffPicture | null | undefined): Promise<Size | null> => {
      if (!picture) return null;
      const image = new Image();
      image.src = urlOf(picture);
      return image.decode().then(
        () => ({ width: image.naturalWidth, height: image.naturalHeight }),
        () => null,
      );
    };
    void Promise.all([read(left), read(right)]).then((found) => live && setSizes(found));
    return () => {
      live = false;
    };
  }, [left, right]);
  return sizes;
}

export function PictureComparison({ left, right }: { left: DiffPicture | null; right: DiffPicture | null }) {
  const { t } = useTranslation();
  const sizes = useSizes([left, right]);
  const both = Boolean(sizes?.[0] && sizes[1]);
  const [chosen, setChosen] = useState<Way>("beside");
  const way = both ? chosen : "beside";
  /** How much of the new one is seen, when they are over one another. */
  const [part, setPart] = useState(0.5);
  /** Null while they are fitted. */
  const [scale, setScale] = useState<number | null>(null);
  const [fitted, setFitted] = useState(1);
  const room = useRef<HTMLDivElement>(null);
  const width = Math.max(1, ...(sizes ?? []).map((size) => size?.width ?? 0));
  const height = Math.max(1, ...(sizes ?? []).map((size) => size?.height ?? 0));

  useEffect(() => {
    const element = room.current;
    if (!element || !sizes) return;
    const fit = () => {
      const across = way === "beside" ? element.clientWidth / 2 : element.clientWidth;
      const most = Math.min((across - 32) / width, (element.clientHeight - 32) / height);
      // An icon is made larger, by whole steps so its points stay square.
      setFitted(most >= 2 ? Math.min(8, Math.floor(most)) : Math.max(LEAST, Math.min(1, most)));
    };
    fit();
    const watch = new ResizeObserver(fit);
    watch.observe(element);
    return () => watch.disconnect();
  }, [sizes, way, width, height]);

  const now = scale ?? fitted;
  const picture = (side: 0 | 1, more: CSSProperties = {}) => {
    const given = side === 0 ? left : right;
    const size = sizes?.[side];
    if (!given || !size) return null;
    return (
      <img
        src={urlOf(given)}
        alt={t(side === 0 ? "diff.picture.before" : "diff.picture.after")}
        draggable={false}
        style={{ width: size.width * now, height: size.height * now, imageRendering: now > 2 ? "pixelated" : "auto", ...more }}
        className="max-w-none shrink-0"
      />
    );
  };

  const move = (event: PointerEvent<HTMLElement>) => {
    const box = event.currentTarget.getBoundingClientRect();
    setPart(clamp((event.clientX - box.left) / box.width, 0, 1));
  };
  const slides = {
    role: "slider",
    tabIndex: 0,
    "aria-label": t("diff.picture.part"),
    "aria-valuenow": Math.round(part * 100),
    onPointerDown: (event: PointerEvent<HTMLElement>) => {
      if (event.button !== 0) return;
      event.currentTarget.setPointerCapture(event.pointerId);
      move(event);
    },
    onPointerMove: (event: PointerEvent<HTMLElement>) => event.currentTarget.hasPointerCapture(event.pointerId) && move(event),
    onKeyDown: (event: KeyboardEvent) => {
      const by = { ArrowLeft: -0.05, ArrowRight: 0.05 }[event.key];
      if (!by) return;
      event.preventDefault();
      setPart((old) => clamp(old + by, 0, 1));
    },
  };
  const over = (top: ReactNode, more: { style?: CSSProperties; className?: string } = {}) => (
    <div className="m-auto shrink-0">
      <div style={{ width: width * now, height: height * now, ...SQUARES, ...more.style }} className={cn("relative", more.className)}>
        <div className="absolute inset-0">{picture(0)}</div>
        {top}
      </div>
    </div>
  );

  const shown = () => {
    if (way === "beside")
      return ([0, 1] as const).map((side) => (
        <div key={side} className={cn("flex min-w-0 flex-1 overflow-auto p-4", side === 1 && "border-l border-border")}>
          <div className="m-auto text-xs text-fg-subtle" style={sizes?.[side] ? SQUARES : undefined}>
            {picture(side) ?? t((side === 0 ? left : right) ? "diff.picture.unreadable" : "diff.picture.none")}
          </div>
        </div>
      ));
    if (way === "swipe")
      return over(
        <div {...slides} className="absolute inset-0 cursor-ew-resize touch-none outline-none focus-visible:ring-2 focus-visible:ring-ring">
          <div className="absolute inset-0" style={{ ...SQUARES, clipPath: `inset(0 0 0 ${part * 100}%)` }}>
            {picture(1)}
          </div>
          <div className="absolute inset-y-0 w-0.5 -translate-x-1/2 bg-primary" style={{ left: `${part * 100}%` }} />
        </div>,
      );
    if (way === "fade") return over(<div className="absolute inset-0">{picture(1, { opacity: part })}</div>);
    // Black where they are the same.
    return over(<div className="absolute inset-0">{picture(1, { mixBlendMode: "difference" })}</div>, { style: { background: "black", isolation: "isolate" } });
  };

  const told = ([0, 1] as const).map((side) => {
    const given = side === 0 ? left : right;
    const size = sizes?.[side];
    return given ? `${size ? `${size.width} × ${size.height} · ` : ""}${pictureSize(given.data)}` : "";
  });
  return (
    <>
      <div className="grid shrink-0 grid-cols-2 border-b border-border text-xs text-fg-subtle">
        <div className="truncate px-3 py-1">{told[0]}</div>
        <div className="truncate border-l border-border px-3 py-1">{told[1]}</div>
      </div>
      <div className="flex h-10 shrink-0 items-center gap-2 border-b border-border px-2">
        <Tabs aria-label={t("diff.picture.way")} value={way} onValueChange={setChosen} items={WAYS.map((value) => ({ value, label: t(`diff.picture.${value}`), disabled: !both && value !== "beside" }))} />
        {way === "fade" && (
          <div {...slides} className="relative h-4 w-40 cursor-pointer touch-none rounded-full outline-none focus-visible:ring-2 focus-visible:ring-ring">
            <span className="absolute inset-x-0 top-1/2 h-1 -translate-y-1/2 rounded-full bg-active" />
            <span className="absolute top-1/2 size-3 -translate-x-1/2 -translate-y-1/2 rounded-full bg-primary" style={{ left: `${part * 100}%` }} />
          </div>
        )}
        <span className="flex-1" />
        <IconButton size="sm" label={t("editor.picture.smaller")} icon={<ZoomOut size={15} />} onClick={() => setScale(clamp(now / STEP, LEAST, MOST))} />
        <span className="w-10 text-center text-xs text-fg-muted tabular-nums">{Math.round(now * 100)}%</span>
        <IconButton size="sm" label={t("editor.picture.larger")} icon={<ZoomIn size={15} />} onClick={() => setScale(clamp(now * STEP, LEAST, MOST))} />
        <IconButton size="sm" label={t("editor.picture.fit")} icon={<Maximize size={15} />} aria-pressed={scale === null} onClick={() => setScale(null)} />
      </div>
      <div ref={room} className={cn("flex min-h-0 flex-1 bg-bg", way !== "beside" && "overflow-auto p-4")}>
        {sizes && shown()}
      </div>
    </>
  );
}
