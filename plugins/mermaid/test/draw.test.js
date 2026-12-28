import assert from "node:assert/strict";
import { test } from "node:test";

import { draw } from "../ui/mermaid/draw.js";

/** @param {string} key @param {Record<string, unknown>} [values] */
const t = (key, values) => `${key} ${JSON.stringify(values ?? {})}`;

test("the kinds of diagrams people write are drawn, with a size of their own", async () => {
  const texts = [
    "flowchart LR\n A[订单] -->|paid| B{Stock?}",
    "graph TD\n A --> B",
    "sequenceDiagram\n Alice->>Bob: Hello",
    "classDiagram\n Animal <|-- Duck",
    "stateDiagram-v2\n [*] --> Still",
    "erDiagram\n USER ||--o{ ORDER : places",
    "gantt\n section A\n Task :a1, 2026-01-01, 30d",
    'pie\n "a" : 1\n "b" : 2',
    "gitGraph\n commit",
    "mindmap\n root\n  a",
  ];
  for (const text of texts) {
    for (const dark of [false, true]) {
      const { svg, width, height } = await draw(text, dark, t);
      assert.ok(width > 0 && height > 0, text);
      assert.ok(svg.slice(0, svg.indexOf(">")).includes(` width="${width}" height="${height}"`), text);
    }
  }
});

test("what a diagram says is text, never run", async () => {
  const { svg } = await draw('flowchart LR\n A["<img src=x onerror=alert(1)>"] --> B\n click B "javascript:alert(1)"', false, t);
  assert.doesNotMatch(svg, /<script|<img|javascript:/);
});

test("a diagram that is wrong says where", async () => {
  await assert.rejects(draw("flowchart LR\n A--", false, t), /mermaid\.wrongAt .*"line":2/);
  await assert.rejects(draw("nonsense", false, t), /mermaid\.unknown/);
  await assert.rejects(draw("x".repeat(100_001), false, t), /mermaid\.large/);
});
