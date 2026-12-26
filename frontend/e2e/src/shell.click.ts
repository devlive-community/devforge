// Shell scripts, `.env` files and Nginx configurations: colors, completion, what is wrong, and
// running a script.
import assert from "node:assert/strict";
import { chmodSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";

import { open, openFile } from "./app.ts";

// Answers as ShellCheck does.
const SHELLCHECK = `#!/bin/sh
echo '{"comments":[{"file":"a","line":7,"endLine":7,"column":6,"endColumn":11,"level":"warning",
"code":2086,"message":"Double quote to prevent globbing and word splitting.","fix":null}]}'
exit 1
`;

test("a script is checked, completes, and runs from the mark beside it", { skip: process.platform === "win32" }, async () => {
  const programs = mkdtempSync(join(tmpdir(), "devforge-click-programs-"));
  writeFileSync(join(programs, "shellcheck"), SHELLCHECK);
  chmodSync(join(programs, "shellcheck"), 0o755);
  const app = await open(
    {
      "hello.sh": '#!/bin/sh\nwho="$1"\n# Says hello.\ngreet() {\n  echo "sum $((40 + 2)) $who"\n}\necho $who!\n\n',
    },
    { programs },
  );
  const { page } = app;
  const list = page.locator(".cm-tooltip-autocomplete");
  try {
    await openFile(page, "hello.sh", 8);
    await page.locator(".cm-df-hl-function:visible", { hasText: "greet" }).waitFor();
    const marked = page.locator(".cm-lintRange-warning:visible");
    await marked.first().waitFor({ timeout: 30_000 });
    await marked.first().hover();
    await page.getByText("Double quote to prevent globbing").first().waitFor();

    await page.keyboard.type("gree");
    await list.getByText("greet", { exact: true }).first().waitFor();
    await page.waitForTimeout(200);
    await page.keyboard.press("Enter");
    await list.waitFor({ state: "detached" });
    const call = page.locator(".cm-line:visible", { hasText: /^greet$/ });
    await call.locator(".cm-df-hl-function").waitFor();

    await page.locator(".cm-df-runPlace").first().click();
    await page.getByRole("menuitem", { name: /^Run “hello.sh”$/ }).click();
    await page.locator("pre", { hasText: "sum 42" }).first().waitFor({ timeout: 60_000 });
    await page.waitForTimeout(500);
    assert.equal(await call.locator(".cm-df-hl-function").count(), 1);
  } finally {
    await app.close();
    rmSync(programs, { recursive: true, force: true });
  }
});

test("environment files and Nginx configurations say what is wrong", async () => {
  const app = await open({
    ".env": "HOST=a\nURL=http://${HOST}/\nHOST=b\n",
    "nginx.conf":
      "http {\n  upstream shop { server 127.0.0.1:81; }\n  server {\n    listen 80\n    location / {\n      proxy_pass http://;\n    }\n  }\n}\n",
    "redis.conf": "bind }\n",
  });
  const { page } = app;
  const list = page.locator(".cm-tooltip-autocomplete");
  try {
    await openFile(page, ".env");
    await page.locator(".cm-df-hl-property:visible", { hasText: "URL" }).waitFor();
    const twice = page.locator(".cm-lintRange-warning:visible");
    await twice.first().waitFor();
    assert.deepEqual(await twice.allTextContents(), ["HOST"]);

    await openFile(page, "nginx.conf", 6);
    const wrong = page.locator(".cm-lintRange-error:visible");
    await wrong.first().waitFor();
    assert.deepEqual(await wrong.allTextContents(), ["80"]);
    await page.keyboard.press("End");
    await page.keyboard.press("ArrowLeft");
    await page.keyboard.type("sho");
    await list.getByText("shop", { exact: true }).first().waitFor();
    await page.waitForTimeout(200);
    await page.keyboard.press("Enter");
    await page.locator(".cm-line:visible", { hasText: "proxy_pass http://shop;" }).waitFor();

    // Another program's file.
    await openFile(page, "redis.conf");
    await page.locator(".cm-line:visible", { hasText: "bind }" }).waitFor();
    await page.waitForTimeout(1000);
    assert.equal(await wrong.count(), 0);
  } finally {
    await app.close();
  }
});

test("a file of variables is completed with the names of those beside it", async () => {
  const app = await open({ "app.env": "URL=http://${\n", ".env.example": "HOST=\nPORT=\n" });
  const { page } = app;
  try {
    await openFile(page, "app.env", 1);
    await page.locator(".cm-df-hl-property:visible", { hasText: "URL" }).waitFor();
    await page.keyboard.type("P");
    await page.getByRole("option", { name: /PORT/ }).first().click();
    const line = page.locator(".cm-line:visible", { hasText: "URL=http://${PORT}" });
    await line.waitFor();
    await line.locator(".cm-df-hl-constant", { hasText: "PORT" }).click({ modifiers: ["ControlOrMeta"] });
    await page.getByRole("tab", { name: ".env.example" }).waitFor();
  } finally {
    await app.close();
  }
});
