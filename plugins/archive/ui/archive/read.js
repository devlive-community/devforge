// The list of an archive's files, for the AI.

import { textOf } from "./list.js";

export default function define() {
  return async (file) => textOf(file.name, (await file.entries()).entries);
}
