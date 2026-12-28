// Pictures put into a document, saved by the core beside it.

import { core } from "../dfp.ts";

const base64 = (blob: Blob) =>
  new Promise<string>((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => resolve(String(reader.result).replace(/^[^,]*,/, ""));
    reader.onerror = () => reject(reader.error ?? new Error("unreadable"));
    reader.readAsDataURL(blob);
  });

/** Saves `picture` beside `document` and resolves with its path from there. */
export async function savePicture(document: string, picture: File): Promise<string | null> {
  const client = await core();
  if (!client) return null;
  const { path } = await client.request<{ path: string }>("files/savePicture", { document, name: picture.name, data: await base64(picture) });
  return path;
}
