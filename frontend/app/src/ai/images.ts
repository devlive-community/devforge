// Pictures that go along with a task: pasted, dropped or chosen, and made small enough to send.

export interface Picture {
  mediaType: string;
  /** Base64. */
  data: string;
}

/** The most pictures of one message. */
export const MOST_PICTURES = 8;
/** The longest side a model looks at; more only costs. */
const SIDE = 1568;
/** What a picture may take before it is made smaller, in bytes. */
const LIGHT = 1_000_000;
const TYPES = ["image/png", "image/jpeg", "image/gif", "image/webp"];

/** The size to draw a picture of `width` × `height` at. */
export function fitted(width: number, height: number): { width: number; height: number } {
  const scale = Math.min(1, SIDE / Math.max(width, height, 1));
  return { width: Math.max(1, Math.round(width * scale)), height: Math.max(1, Math.round(height * scale)) };
}

export function urlOf(picture: Picture): string {
  return `data:${picture.mediaType};base64,${picture.data}`;
}

/** `blob` as it is sent to the core. */
export async function encoded(blob: Blob): Promise<Picture> {
  const url = await new Promise<string>((done, fail) => {
    const reader = new FileReader();
    reader.onload = () => done(String(reader.result));
    reader.onerror = () => fail(reader.error ?? new Error("unreadable"));
    reader.readAsDataURL(blob);
  });
  return { mediaType: blob.type, data: url.slice(url.indexOf(",") + 1) };
}

/** `file` as it is sent; null when it is no picture the page can read. */
export async function pictureOf(file: Blob): Promise<Picture | null> {
  if (!file.type.startsWith("image/")) return null;
  let bitmap: ImageBitmap;
  try {
    bitmap = await createImageBitmap(file);
  } catch {
    return null;
  }
  const { width, height } = fitted(bitmap.width, bitmap.height);
  if (TYPES.includes(file.type) && width === bitmap.width && file.size <= LIGHT) {
    bitmap.close();
    return encoded(file);
  }
  const canvas = document.createElement("canvas");
  canvas.width = width;
  canvas.height = height;
  canvas.getContext("2d")?.drawImage(bitmap, 0, 0, width, height);
  bitmap.close();
  const drawn = (type: string) => new Promise<Blob | null>((done) => canvas.toBlob(done, type, 0.85));
  const png = await drawn("image/png");
  const blob = png && png.size <= LIGHT ? png : await drawn("image/jpeg");
  return blob && encoded(blob);
}

/** The pictures of what was pasted or dropped. */
export function picturesIn(data: DataTransfer | null): File[] {
  return [...(data?.files ?? [])].filter((file) => file.type.startsWith("image/"));
}
