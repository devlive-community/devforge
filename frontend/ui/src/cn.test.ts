import { equal } from "node:assert/strict";
import { test } from "node:test";

import { cn } from "./cn.ts";

test("later token utilities win over earlier ones", () => {
  equal(cn("bg-surface text-fg", "bg-hover"), "text-fg bg-hover");
  equal(cn("h-control-md", "h-control-sm"), "h-control-sm");
  equal(cn("rounded-control", "rounded-card"), "rounded-card");
  equal(cn("shadow-card", "shadow-popover"), "shadow-popover");
});

test("text colors and text sizes do not conflict", () => {
  equal(cn("text-fg-muted", "text-xs"), "text-fg-muted text-xs");
});

test("falsy parts are dropped", () => {
  equal(cn("a", false, undefined, null, "b"), "a b");
});
