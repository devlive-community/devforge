// The text of a document for the AI, page by page.

import { openPdf, why } from "./open.js";
import { pageText } from "./text.js";

/** The most text given; no model reads more. */
const MOST = 2_000_000;

export default function define(sdk) {
  return async function read(file) {
    let opened;
    try {
      opened = await openPdf(file);
      const { doc, broken } = opened;
      const parts = [];
      let length = 0;
      let some = false;
      for (let number = 1; number <= doc.numPages; number += 1) {
        const page = await Promise.race([doc.getPage(number), broken]);
        const text = pageText((await Promise.race([page.getTextContent(), broken])).items);
        page.cleanup();
        some ||= text !== "";
        // For the model, so in one language.
        const part = `=== Page ${number} of ${doc.numPages} ===\n${text || "(no text on this page; it may be a picture)"}\n`;
        length += part.length;
        if (length > MOST) {
          parts.push(`(the text of pages ${number}-${doc.numPages} is left out)\n`);
          break;
        }
        parts.push(part);
      }
      if (!some) throw Object.assign(new Error(sdk.t("pdf.noText")), { told: true });
      return parts.join("\n");
    } catch (reason) {
      throw reason?.told ? reason : new Error(why(sdk, reason));
    } finally {
      opened?.close();
    }
  };
}
