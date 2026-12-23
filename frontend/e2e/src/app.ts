// The application in a browser without a window: the real pages, core and plugins on a scratch
// project. Everything a test makes is in one temporary folder, removed at its end.
import { type ChildProcess, spawn } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { createInterface } from "node:readline";

import { type Browser, type Page, chromium } from "playwright-core";

const ROOT = resolve(import.meta.dirname, "../../..");
const TARGET = process.env.CARGO_TARGET_DIR ?? join(ROOT, "target");
const HOST = join(TARGET, "debug/examples", process.platform === "win32" ? "page_host.exe" : "page_host");
const PAGE = join(ROOT, "frontend/app/dist");
const PLUGINS = join(TARGET, "bundled-plugins");

/** An installed browser ("chrome", "msedge") to use in place of the downloaded one. */
const CHANNEL = process.env.CLICK_BROWSER;

export interface App {
  page: Page;
  /** The project's folder. */
  project: string;
  /** Loads the page again, as opening the project's window again does. */
  reload(): Promise<void>;
  /** Ends it all; throws when the page reported an error nobody expected. */
  close(): Promise<void>;
}

function address(host: ChildProcess): Promise<string> {
  return new Promise((found, failed) => {
    if (!host.stdout) return failed(new Error("the host has no output"));
    createInterface({ input: host.stdout }).once("line", found);
    host.once("error", failed);
    host.once("exit", (code) => failed(new Error(`the host ended with ${code}`)));
  });
}

/** Opens a project of `files` (path to text). */
export async function open(files: Record<string, string>): Promise<App> {
  for (const [what, how] of [
    [HOST, "cargo build -p devforge-desktop --features headless --example page_host"],
    [join(PAGE, "index.html"), "pnpm --filter @devforge/app build"],
    [PLUGINS, "cargo xtask bundle-plugins"],
  ] as const) {
    if (!existsSync(what)) throw new Error(`${what} is missing: run ${how}`);
  }
  const folder = realpathSync(mkdtempSync(join(tmpdir(), "devforge-click-")));
  const project = join(folder, "demo");
  for (const [path, text] of Object.entries(files)) {
    mkdirSync(dirname(join(project, path)), { recursive: true });
    writeFileSync(join(project, path), text);
  }
  const host = spawn(HOST, [PAGE, join(folder, "home"), project, PLUGINS], { stdio: ["ignore", "pipe", "inherit"] });
  const ended = new Promise((done) => host.once("exit", done));
  let browser: Browser | undefined;
  const stop = async () => {
    await browser?.close();
    if (host.exitCode === null && host.kill()) await ended;
    rmSync(folder, { recursive: true, force: true, maxRetries: 5, retryDelay: 200 });
  };
  try {
    const url = await address(host);
    browser = await chromium.launch(CHANNEL ? { channel: CHANNEL } : {});
    const page = await browser.newPage({ viewport: { width: 1400, height: 900 }, locale: "en-US" });
    page.setDefaultTimeout(15_000);
    const errors: string[] = [];
    page.on("pageerror", (error) => errors.push(String(error)));
    page.on("console", (message) => {
      if (message.type() === "error") errors.push(message.text());
    });
    const ready = () => page.getByRole("menubar").waitFor();
    await page.goto(url);
    await ready();
    return {
      page,
      project,
      reload: async () => {
        await page.reload();
        await ready();
      },
      close: async () => {
        await stop();
        if (errors.length > 0) throw new Error(`the page reported errors:\n${errors.join("\n")}`);
      },
    };
  } catch (error) {
    await stop();
    throw error;
  }
}

/** What a user sees change: the page's elements, the editor's text and the selection. */
async function visible(page: Page): Promise<string> {
  const elements = await page.locator("body").ariaSnapshot();
  const editor = await page.evaluate(() =>
    [...document.querySelectorAll(".cm-line, .cm-df-breakpoint")].map((e) => e.textContent).concat(String(getSelection())),
  );
  return [elements, ...editor].join("\n");
}

/** What the page shows once nothing has changed for a moment. */
export async function settled(page: Page): Promise<string> {
  let last = await visible(page);
  for (let same = 0; same < 3; ) {
    await page.waitForTimeout(100);
    const now = await visible(page);
    same = now === last ? same + 1 : 0;
    last = now;
  }
  return last;
}

/** Whether the page comes to show something else than `before`. */
export async function changes(page: Page, before: string): Promise<boolean> {
  for (const end = Date.now() + 5_000; Date.now() < end; await page.waitForTimeout(50)) {
    if ((await visible(page)) !== before) return true;
  }
  return false;
}

/** Opens a file at the top of the project from the project view, with the cursor on `line`. */
export async function openFile(page: Page, name: string, line = 1): Promise<void> {
  await page.getByRole("treeitem", { name }).dblclick();
  await page.getByRole("tab", { name }).first().waitFor();
  await page.locator(".cm-line:visible").nth(line - 1).click();
}

/** Makes every message to the core take `ms` from now on, as on a busy machine. */
export async function slow(page: Page, ms: number): Promise<void> {
  await page.route("**/send", async (route) => {
    await new Promise((done) => setTimeout(done, ms));
    // The page may be gone meanwhile.
    await route.continue().catch(() => {});
  });
}

/** Chooses an item of the main menu by its text. */
export async function choose(page: Page, menu: string, item: string): Promise<void> {
  await page.getByRole("menubar").getByRole("menuitem", { name: menu, exact: true }).click();
  await page.getByRole("menu").getByRole("menuitem").filter({ has: page.getByText(item, { exact: true }) }).click();
}
