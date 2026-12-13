import { deepEqual } from "node:assert/strict";
import { test } from "node:test";

import { filterOptions } from "./combobox.ts";

const options = [
  { value: "com.example.App", detail: "app" },
  { value: "com.example.Tool", label: "Tool" },
  { value: "org.other.Main", detail: "cli" },
];

test("typing keeps the options holding the text in their value, label or detail", () => {
  deepEqual(
    filterOptions(options, "EXAMPLE").map((o) => o.value),
    ["com.example.App", "com.example.Tool"],
  );
  deepEqual(
    filterOptions(options, "cli").map((o) => o.value),
    ["org.other.Main"],
  );
  deepEqual(
    filterOptions(options, "  ").length,
    3,
    "nothing typed lists every option",
  );
  deepEqual(filterOptions(options, "zzz"), []);
});
