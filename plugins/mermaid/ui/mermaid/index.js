// Mermaid blocks as pictures: gives the page what draws them (`DrawBlock` in the plugin SDK).

import { draw } from "./draw.js";

/** @param {any} sdk */
export default function define(sdk) {
  return (/** @type {string} */ text, /** @type {{ dark: boolean }} */ { dark }) => draw(text, dark, sdk.t);
}
