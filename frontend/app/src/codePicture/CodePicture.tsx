import { MOST_PICTURED, type Editor, type PictureOptions, type PicturedCode, drawCode, picturedCode } from "@devforge/editor";
import { Button, Checkbox, Modal, toast } from "@devforge/ui";
import { type RefObject, useLayoutEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { create } from "zustand";

import { encoded } from "../ai/images.ts";
import { core } from "../dfp.ts";
import { errorText } from "../errors.ts";

interface Shown {
  code: PicturedCode | null;
  /** The file's name. */
  name: string;
  /** What the user chose last, until the window closes. */
  titled: boolean;
  numbers: boolean;
  framed: boolean;
}

const useCodePicture = create<Shown>(() => ({ code: null, name: "", titled: true, numbers: true, framed: true }));

/** Asks how the selected lines of `view`, or all of them, are to look as a picture. */
export function showCodePicture(view: Editor["view"], name: string): void {
  useCodePicture.setState({ code: picturedCode(view), name });
}

function pngOf(canvas: HTMLCanvasElement): Promise<Blob> {
  return new Promise((done, fail) => canvas.toBlob((blob) => (blob ? done(blob) : fail({ code: "shell.picture-invalid" })), "image/png"));
}

/** The picture itself. It is drawn from here as the dialog has no content before it is open. */
function Drawing({ canvas, code, title, numbers, framed }: { canvas: RefObject<HTMLCanvasElement | null>; code: PicturedCode } & PictureOptions) {
  const { t } = useTranslation();
  useLayoutEffect(() => {
    if (canvas.current) drawCode(canvas.current, code, { title, numbers, framed });
  }, [canvas, code, title, numbers, framed]);
  return <canvas ref={canvas} role="img" aria-label={t("codePicture.title")} className="max-w-full" />;
}

/** The picture of the chosen code, to copy or save. */
export function CodePictureDialog() {
  const { t } = useTranslation();
  const { code, name, titled, numbers, framed } = useCodePicture();
  const canvas = useRef<HTMLCanvasElement>(null);
  const [busy, setBusy] = useState(false);
  const close = () => useCodePicture.setState({ code: null });
  const carryOut = async (work: (from: HTMLCanvasElement) => Promise<string | null>) => {
    if (!canvas.current) return;
    setBusy(true);
    try {
      const said = await work(canvas.current);
      if (said) {
        toast({ title: said });
        close();
      }
    } catch (reason) {
      toast({ title: errorText(reason), tone: "danger" });
    } finally {
      setBusy(false);
    }
  };
  const copy = () =>
    carryOut(async (from) => {
      // The promise is handed over at once: WebKit only allows it as part of the click.
      await navigator.clipboard.write([new ClipboardItem({ "image/png": pngOf(from) })]);
      return t("codePicture.copied");
    });
  const save = () =>
    carryOut(async (from) => {
      const { data } = await encoded(await pngOf(from));
      const client = await core();
      const answer = await client?.request<{ path: string | null }>("shell/savePicture", { name: `${name}.png`, data });
      return answer?.path ? t("codePicture.saved", { path: answer.path }) : null;
    });

  return (
    <Modal open={code !== null} onOpenChange={(next) => !next && close()} title={t("codePicture.title")} closeLabel={t("common.close")} size="lg">
      <div className="flex h-[460px] flex-col gap-3">
        <div className="flex flex-wrap items-center gap-4">
          <Checkbox checked={titled} onCheckedChange={(on) => useCodePicture.setState({ titled: on })} label={t("codePicture.name")} />
          <Checkbox checked={numbers} onCheckedChange={(on) => useCodePicture.setState({ numbers: on })} label={t("codePicture.numbers")} />
          <Checkbox checked={framed} onCheckedChange={(on) => useCodePicture.setState({ framed: on })} label={t("codePicture.framed")} />
        </div>
        <div className="min-h-0 flex-1 overflow-auto rounded-control border border-border bg-bg p-3">
          {code && <Drawing canvas={canvas} code={code} title={titled ? name : ""} numbers={numbers} framed={framed} />}
        </div>
        <div className="flex items-center gap-2">
          <span className="min-w-0 flex-1 text-xs text-fg-muted">
            {code && code.left > 0 && t("codePicture.left", { most: MOST_PICTURED, count: code.left })}
          </span>
          <Button variant="secondary" disabled={busy} onClick={() => void save()}>
            {t("codePicture.save")}
          </Button>
          <Button variant="primary" disabled={busy} onClick={() => void copy()}>
            {t("codePicture.copy")}
          </Button>
        </div>
      </div>
    </Modal>
  );
}
