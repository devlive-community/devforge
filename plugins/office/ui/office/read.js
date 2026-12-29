// The text of a document for the AI.

import { openOffice, why } from "./open.js";
import { textOf } from "./text.js";

export default function define(sdk) {
  return async function read(file) {
    let text;
    try {
      text = textOf(await openOffice(file));
    } catch (reason) {
      throw new Error(why(sdk, reason));
    }
    if (!text) throw new Error(sdk.t("office.noText"));
    return text;
  };
}
