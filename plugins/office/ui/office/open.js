// Opens a document of any of the three kinds.

import { readSheets } from "./sheets.js";
import { readSlides } from "./slides.js";
import { readWord } from "./word.js";
import { mainPart } from "./xml.js";
import { openZip, told } from "./zip.js";

export async function openOffice(file) {
  const zip = await openZip(file);
  const main = await mainPart(zip);
  if (!main || !zip.has(main)) throw told("damaged");
  const read = main.startsWith("word/") ? readWord : main.startsWith("xl/") ? readSheets : main.startsWith("ppt/") ? readSlides : byName(file.name);
  return { ...(await read(zip, main)), zip };
}

function byName(name) {
  if (/\.(docx|docm|dotx)$/i.test(name)) return readWord;
  return /\.(xlsx|xlsm|xltx)$/i.test(name) ? readSheets : readSlides;
}

/** Why a document cannot be shown or read, in words. */
export function why(sdk, reason) {
  if (reason?.code) return sdk.t(`office.${reason.code}`);
  return sdk.t("office.failed", { reason: reason?.message ?? String(reason) });
}
