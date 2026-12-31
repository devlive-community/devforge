// The marketplace from its publishing tool to an installed plugin: a repository made with keys of
// its own, a download service that gives the paid plugins to one license only, and the pages.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { createServer, type Server } from "node:http";
import type { AddressInfo } from "node:net";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { after, before, test } from "node:test";

import { choose, open, openFile, XTASK, slow } from "./app.ts";

const LICENSE = "DFL1.test.license";
let folder: string;
let server: Server;
let base: string;
/** What the service was asked, without what is random. */
let asked: string[] = [];
/** Whether the service answers at all. */
let up = true;

function write(path: string, text: string) {
  mkdirSync(dirname(path), { recursive: true });
  writeFileSync(path, text);
}

/** A plugin without code, as sources and as assembled for publishing. */
function plugin(name: string, title: string, more: string) {
  const id = `org.example.${name}`;
  const kind = more.includes("[pack]") ? 'kind = "pack"\n' : "";
  const manifest = `schema = 1\n[plugin]\nid = "${id}"\n${kind}name = "plugin.${name}.name"\nversion = "1.0.0"\n${more}\n`;
  write(join(folder, "code/plugins", name, "plugin.toml"), manifest);
  write(join(folder, "bundles", id, "plugin.toml"), manifest);
  write(join(folder, "bundles", id, "locales/en.json"), JSON.stringify({ [`plugin.${name}.name`]: title, [`plugin.${name}.description`]: `About ${title}` }));
}

before(async () => {
  folder = mkdtempSync(join(tmpdir(), "devforge-market-"));
  const members = (...names: string[]) => `[pack]\nmembers = [${names.map((n) => `{ id = "org.example.${n}", version = ">=1.0.0" }`).join(", ")}]`;
  plugin("notes", "Notes", "");
  plugin("lists", "Lists", "");
  plugin("writing", "Writing Pack", members("notes", "lists"));
  const files = (ends: string) => `[[extensions."org.devlive.devforge.platform.language"]]\nid = "basic"\nextensions = ["${ends}"]`;
  plugin("basic", "Basic", `category = "language"\n${files(".basic")}`);
  plugin("ledger", "Ledger", 'edition = "ultimate"');
  const code = join(folder, "code");
  const who = ["-c", "user.name=Click Test", "-c", "user.email=click@example.com", "-c", "commit.gpgsign=false"];
  for (const args of [["init", "-q"], ["add", "."], [...who, "commit", "-q", "-m", "Start"]]) execFileSync("git", args, { cwd: code });

  const repository = join(folder, "repository");
  const keys = join(folder, "keys");
  const tool = (args: string[], env = {}) => execFileSync(XTASK, ["plugin-repo", ...args], { env: { ...process.env, ...env }, stdio: "pipe" });
  tool(["keygen", keys]);
  tool(["init", repository, "--keys", keys]);
  const key = (role: string) => readFileSync(join(keys, `${role}.key`), "utf8").trim();
  tool(
    ["publish", repository, "--from", join(folder, "bundles"), "--source", code, "--catalog", join(folder, "catalog.json"), "--commit", "0".repeat(40), "--generation", "1"],
    { DEVFORGE_PLUGINS_TIMESTAMP_KEY: key("timestamp"), DEVFORGE_PLUGINS_SNAPSHOT_KEY: key("snapshot"), DEVFORGE_PLUGINS_TARGETS_KEY: key("targets") },
  );
  const catalog = JSON.parse(readFileSync(join(folder, "catalog.json"), "utf8")) as { plugins: { id: string; version: string; sources: Record<string, string> }[] };

  server = createServer((request, response) => {
    const url = new URL(request.url ?? "/", "http://service.test");
    if (!up) return void response.writeHead(503).end('{"error":"source_unavailable"}');
    const wanted = /^\/service\/plugins\/([^/]+)\/versions\/([^/]+)\/download$/.exec(url.pathname);
    if (wanted) {
      const source = url.searchParams.get("source") ?? "";
      const row = catalog.plugins.find((p) => p.id === wanted[1] && p.version === wanted[2]);
      const place = row?.sources[source];
      const refuse = (status: number, error: string) => response.writeHead(status, { "Content-Type": "application/json" }).end(JSON.stringify({ error }));
      asked.push(`download ${wanted[1]} ${source}`);
      if (!place) return void refuse(404, "not_found");
      if (source === "ultimate") {
        if (!request.headers.authorization) return void refuse(401, "license_required");
        if (request.headers.authorization !== `Bearer ${LICENSE}`) return void refuse(403, "license_expired");
      }
      return void response.writeHead(302, { Location: `${base}/files/${place}`, "X-Forge-Attempt-Id": "a1", "X-Forge-Receipt": "r1" }).end();
    }
    if (url.pathname === "/service/downloads/a1/complete") {
      asked.push("complete");
      request.resume();
      return void response.writeHead(204).end();
    }
    const file = join(repository, url.pathname.replace(/^\/files\//, ""));
    // The license key goes to the service only.
    if (request.headers.authorization) asked.push("license sent to the files");
    if (url.pathname.startsWith("/files/") && existsSync(file)) return void response.writeHead(200).end(readFileSync(file));
    response.writeHead(404).end();
  });
  await new Promise<void>((done) => server.listen(0, "127.0.0.1", done));
  base = `http://127.0.0.1:${(server.address() as AddressInfo).port}`;
});

after(() => {
  server.close();
  server.closeAllConnections();
  rmSync(folder, { recursive: true, force: true });
});

const market = (license?: string) => ({ url: `${base}/files`, root: join(folder, "repository/1.root.json"), service: `${base}/service`, ...(license ? { license } : {}) });

test("the first run offers what the marketplace has, and installs a pack with its members", async () => {
  asked = [];
  const app = await open({ "a.txt": "" }, { market: market(), welcome: true });
  const { page } = app;
  try {
    const wizard = page.getByRole("dialog");
    await wizard.getByRole("checkbox", { name: /Writing Pack/ }).click();
    await wizard.getByRole("checkbox", { name: /Basic/ }).waitFor();
    // What a pack brings is not offered by itself.
    assert.equal(await wizard.getByText("Notes", { exact: true }).count(), 0);
    await wizard.getByRole("button", { name: /^Install/ }).click();
    await page.getByText("1 stack installed").first().waitFor();
    assert.deepEqual([...asked].filter((a) => a !== "complete").sort(), ["download org.example.lists community", "download org.example.notes community", "download org.example.writing community"]);
  } finally {
    await app.close();
  }
});

test("the first run says why the marketplace cannot be read, and tries again", async () => {
  up = false;
  const app = await open({ "a.txt": "" }, { market: market(), welcome: true });
  const { page } = app;
  try {
    const wizard = page.getByRole("dialog");
    const again = wizard.getByRole("button", { name: "Try Again" });
    await again.waitFor();
    up = true;
    await again.click();
    await wizard.getByRole("checkbox", { name: /Writing Pack/ }).waitFor();
  } finally {
    up = true;
    await app.close();
  }
});

for (const [license, what] of [
  [undefined, "needs a license"],
  ["DFL1.old.license", "says the license has expired"],
  [LICENSE, "installs with the license"],
] as const) {
  test(`a paid plugin ${what}`, async () => {
    asked = [];
    const app = await open({ "a.txt": "" }, { market: market(license) });
    const { page } = app;
    try {
      await choose(page, "File", "Settings…");
      const settings = page.getByRole("dialog", { name: "Settings" });
      await settings.getByText("Plugins", { exact: true }).first().click();
      await settings.getByRole("tab", { name: "Marketplace" }).click();
      const row = settings.getByRole("listitem").filter({ hasText: "Ledger" });
      await row.waitFor();
      if (!license) {
        await row.getByRole("button", { name: "Activate…" }).waitFor();
        assert.deepEqual(asked, []);
        return;
      }
      await row.getByRole("button", { name: "Install" }).click();
      if (license === LICENSE) {
        // The review, in place of the list.
        await settings.getByText("This plugin asks for no permissions").waitFor();
        await settings.getByRole("button", { name: "Install", exact: true }).click();
        await settings.getByRole("tab", { name: "Marketplace" }).click();
        await row.getByText("Installed", { exact: true }).waitFor();
      } else {
        await page.getByText("Your license has ended, so Ledger was not downloaded; renew it on the License page").first().waitFor();
      }
      assert.ok(asked.includes("download org.example.ledger ultimate"));
      assert.ok(!asked.includes("license sent to the files"));
    } finally {
      await app.close();
    }
  });
}

test("a file no plugin knows gets one suggested, which is installed or not suggested again", async () => {
  const files = { "a.basic": "one\n", "b.txt": "two\n" };
  const app = await open(files, { market: market() });
  const { page } = app;
  const suggested = page.getByText("A plugin for .basic files is available");
  try {
    await openFile(page, "a.basic");
    await suggested.waitFor();
    // Not for a file no plugin on offer knows either.
    await openFile(page, "b.txt");
    await suggested.waitFor({ state: "detached" });
    await page.getByRole("tab", { name: "a.basic" }).click();
    await page.getByRole("button", { name: "Install Basic" }).click();
    await page.getByText("Basic is installed").first().waitFor();
    await suggested.waitFor({ state: "detached" });
  } finally {
    await app.close();
  }
  const other = await open(files, { market: market() });
  try {
    const bar = other.page.getByText("A plugin for .basic files is available");
    await openFile(other.page, "a.basic");
    // It goes only once the answer is kept, however long that takes.
    await slow(other.page, 400);
    await other.page.getByRole("button", { name: "Don’t suggest for .basic" }).click();
    await bar.waitFor({ state: "detached" });
    await other.page.unroute("**/send");
    await other.reload();
    await openFile(other.page, "a.basic");
    await other.page.waitForTimeout(1500);
    assert.equal(await bar.count(), 0);
  } finally {
    await other.close();
  }
});
