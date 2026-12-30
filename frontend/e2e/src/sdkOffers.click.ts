// An SDK a language needs is got by the IDE: installed by the package manager of the system where
// its makers have no build, and used at once. A Kotlin file no build tool describes runs by itself.
import { chmodSync, mkdirSync, mkdtempSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";

import { choose, open, openFile } from "./app.ts";

const patient = { timeout: 60_000 };
const posix = process.platform !== "win32";

/** A folder of made programs. */
function made(): { folder: string; put: (path: string, text: string) => void } {
  const folder = realpathSync(mkdtempSync(join(tmpdir(), "devforge-made-")));
  const put = (path: string, text: string) => {
    mkdirSync(join(folder, path, ".."), { recursive: true });
    writeFileSync(join(folder, path), text);
    chmodSync(join(folder, path), 0o755);
  };
  return { folder, put };
}

test("Lua is installed by the package manager and found afterwards", { skip: !posix }, async () => {
  const { folder, put } = made();
  // Stands for Homebrew: knows one Lua, and puts it where programs are found.
  const known = JSON.stringify({ formulae: [{ name: "lua@5.4", versions: { stable: "5.4.99" }, installed: [] }] });
  put(
    "bin/brew",
    `#!/bin/sh
if [ "$1" = info ]; then echo '${known}'; exit 0; fi
echo "pouring $*"
printf '#!/bin/sh\\necho "Lua 5.4.99"\\n' > '${folder}/programs/lua5.4'
chmod 755 '${folder}/programs/lua5.4'
`,
  );
  mkdirSync(join(folder, "programs"));
  const app = await open({ "a.txt": "x\n" }, { programs: join(folder, "programs"), homebrew: folder, bare: true });
  try {
    const { page } = app;
    await choose(page, "File", "Settings…");
    const settings = page.getByRole("dialog", { name: "Settings" });
    await settings.getByRole("navigation").getByText("Toolchains", { exact: true }).click();
    await settings.getByRole("tab", { name: /^Lua/ }).click(patient);
    await settings.getByRole("button", { name: "Download…" }).click();
    const offer = page.getByRole("dialog", { name: "Download a Lua" });
    // The version only the made one has: never one of this computer.
    await offer.getByRole("radio").filter({ hasText: "lua@5.4" }).filter({ hasText: "5.4.99" }).click(patient);
    await offer.getByText("Installed on your system by Homebrew").waitFor();
    await offer.getByRole("button", { name: "Download", exact: true }).click();
    await settings.getByText("5.4.99").first().waitFor(patient);
    if (process.env["CLICK_SHOTS"]) await page.screenshot({ path: join(process.env["CLICK_SHOTS"], "sdk-offers.png") });
  } finally {
    await app.close();
    rmSync(folder, { recursive: true, force: true });
  }
});

test("a Kotlin file without a build tool runs with the compiler of this computer", { skip: !posix }, async () => {
  const { folder, put } = made();
  put("kotlinc/build.txt", "2.2.20-release-333");
  // Stands for the compiler: answers a program that says what it was started with.
  put(
    "kotlinc/bin/kotlinc",
    `#!/bin/sh
work=$(mktemp -d)
printf 'public class Main { public static void main(String[] a) { System.out.println("compiled and ran " + a.length); } }' > "$work/Main.java"
"$JAVA_HOME/bin/javac" -d "$work" "$work/Main.java" && "$JAVA_HOME/bin/jar" --create --file "$4" --main-class Main -C "$work" Main.class
echo "compiling $1" | sed 's|/.*/||'
`,
  );
  const app = await open({ "hello.kt": 'fun main() {\n    println("hello")\n}\n' }, { programs: join(folder, "kotlinc/bin") });
  try {
    const { page } = app;
    await openFile(page, "hello.kt");
    await page.locator(".cm-df-runPlace").first().click(patient);
    await page.getByRole("menuitem", { name: /^Run “[^”]+”$/ }).click();
    await page.getByText("compiled and ran 0").first().waitFor(patient);
  } finally {
    await app.close();
    rmSync(folder, { recursive: true, force: true });
  }
});
