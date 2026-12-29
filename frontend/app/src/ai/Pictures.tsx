// The pictures that go along with a task: those there are, and the button that adds some.

import { IconButton, toast } from "@devforge/ui";
import i18next from "i18next";
import { ImagePlus, X } from "lucide-react";
import { useRef, type Dispatch, type SetStateAction } from "react";
import { useTranslation } from "react-i18next";

import { MOST_PICTURES, pictureOf, urlOf, type Picture } from "./images.ts";

/** Adds the pictures `files` are, and says which cannot go along. */
export async function addPictures(files: File[], set: Dispatch<SetStateAction<Picture[]>>): Promise<void> {
  const made = await Promise.all(files.map(pictureOf));
  const read = made.filter((picture) => picture !== null);
  if (read.length < files.length) toast({ title: i18next.t("ai.agent.pictureUnreadable"), tone: "warning" });
  set((now) => {
    if (now.length + read.length > MOST_PICTURES) toast({ title: i18next.t("ai.agent.pictureMost", { count: MOST_PICTURES }), tone: "warning" });
    return [...now, ...read].slice(0, MOST_PICTURES);
  });
}

export function PictureList({ pictures, onRemove }: { pictures: Picture[]; onRemove: (at: number) => void }) {
  const { t } = useTranslation();
  if (!pictures.length) return null;
  return (
    <ul aria-label={t("ai.agent.pictures")} className="flex flex-wrap gap-1">
      {pictures.map((picture, i) => (
        <li key={i} className="relative">
          <img src={urlOf(picture)} alt={t("ai.agent.picture")} className="size-12 rounded-md border border-border object-cover" />
          <button
            type="button"
            aria-label={t("ai.agent.pictureRemove")}
            onClick={() => onRemove(i)}
            className="absolute -top-1 -right-1 rounded-full border border-border bg-elevated p-0.5 text-fg-muted hover:text-fg focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
          >
            <X size={10} />
          </button>
        </li>
      ))}
    </ul>
  );
}

export function PictureButton({ onFiles }: { onFiles: (files: File[]) => void }) {
  const { t } = useTranslation();
  const files = useRef<HTMLInputElement>(null);
  return (
    <>
      <input
        ref={files}
        type="file"
        accept="image/*"
        multiple
        hidden
        aria-label={t("ai.agent.pictureAdd")}
        onChange={(event) => {
          onFiles([...(event.target.files ?? [])]);
          event.target.value = "";
        }}
      />
      <IconButton size="sm" label={t("ai.agent.pictureAdd")} icon={<ImagePlus size={14} />} onClick={() => files.current?.click()} />
    </>
  );
}
