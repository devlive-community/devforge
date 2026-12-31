// The application in a browser without a window: the real pages, core and plugins on a scratch
// project. Everything a test makes is in one temporary folder, removed at its end.
import { type ChildProcess, execFileSync, spawn } from "node:child_process";
import { constants, cpSync, existsSync, mkdirSync, mkdtempSync, readdirSync, realpathSync, rmSync, writeFileSync, symlinkSync } from "node:fs";
import { tmpdir } from "node:os";
import { basename, delimiter, dirname, join, resolve } from "node:path";
import { createInterface } from "node:readline";

import { type Browser, type Page, chromium } from "playwright-core";

const ROOT = resolve(import.meta.dirname, "../../..");
const TARGET = process.env.CARGO_TARGET_DIR ?? join(ROOT, "target");
/** Another distribution brings its own host, and folders of plugins besides these. */
const HOST = process.env.CLICK_HOST ?? join(TARGET, "debug/examples", process.platform === "win32" ? "page_host.exe" : "page_host");
/** The core without windows, for projects on other computers. */
const SERVER = join(TARGET, "debug", process.platform === "win32" ? "devforge-server.exe" : "devforge-server");
/** The repository's own tool, built by `cargo xtask bundle-plugins`. */
export const XTASK = join(TARGET, "debug", process.platform === "win32" ? "xtask.exe" : "xtask");
const PAGE = join(ROOT, "frontend/app/dist");
const PLUGINS = [join(TARGET, "bundled-plugins"), ...(process.env.CLICK_PLUGINS?.split(delimiter) ?? [])];

/** An installed browser ("chrome", "msedge") to use in place of the downloaded one. */
const CHANNEL = process.env.CLICK_BROWSER;

/** A `resources` folder of an earlier home, so that large downloads are not repeated. */
const RESOURCES = process.env.CLICK_RESOURCES;

export interface App {
  page: Page;
  /** The project's folder. */
  project: string;
  /** Loads the page again, as opening the project's window again does. */
  reload(): Promise<void>;
  /** The program the page talks to. */
  host: ChildProcess;
  /** Errors of the page that say this are no failure from now on. */
  allow(error: RegExp): void;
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

interface Options {
  /** Commits the files to a Git repository. */
  git?: boolean;
  /** Plugins to leave out, by the last part of their ids. */
  without?: string[];
  /** Plugins the user has besides, by id: their files. */
  own?: Record<string, Record<string, string>>;
  /** The user's settings besides the language. */
  settings?: Record<string, unknown>;
  /** A folder whose programs are found before all others. */
  programs?: string;
  /** Where Homebrew is for the IDE. None unless given: no test may install on this computer. */
  homebrew?: string;
  /** Finds Node.js and what the system brings, and nothing the user installed. */
  bare?: boolean;
  /** Runs the core in a `devforge-server`, as for a project on another computer. */
  remote?: boolean;
  /** The official marketplace: where its metadata is, the trusted root's file, its download service and the license key held. */
  market?: { url: string; root: string; service: string; license?: string };
  /** Shows the welcome window in place of the project. */
  welcome?: boolean;
  /** A folder that is there already, in place of files. It is opened as it is, and stays. */
  project?: string;
  /** Runs in the page before the application does. */
  before?: () => void;
}

/**
 * Removes `folder`. A language server may still be saving there after the host has ended, and
 * `maxRetries` of `rmSync` does not look for the files that came since.
 */
async function removed(folder: string) {
  for (let left = 20; ; left--) {
    try {
      return rmSync(folder, { recursive: true, force: true });
    } catch (error) {
      if (left === 0) throw error;
      await new Promise((done) => setTimeout(done, 250));
    }
  }
}

/** Nobody answers the question before a download, unless a test is about it. */
const UNASKED = { "network.downloads": "always" };
/** Files whose language server is large or comes from where a test must not go: those are declined. */
const SERVED = /\.(lua|php|rb|kt|kts|c|cc|cpp|h|hpp)$/;
const SERVERS = /kotlin-server|clangd|lua-language-server|phpactor|ruby-lsp/;

/** Opens a project of `files` (path to text). */
export async function open(files: Record<string, string>, { git = false, without = [], own = {}, settings: chosen = {}, programs, homebrew, bare = false, remote = false, market, welcome = false, project: existing, before }: Options = {}): Promise<App> {
  for (const [what, how] of [
    [HOST, "cargo build -p devforge-desktop --features headless --example page_host"],
    [join(PAGE, "index.html"), "pnpm --filter @devforge/app build"],
    ...(remote ? [[SERVER, "cargo build -p devforge-desktop --features headless --bin devforge-server"] as const] : []),
    ...PLUGINS.map((plugins) => [plugins, "cargo xtask bundle-plugins"] as const),
  ] as const) {
    if (!existsSync(what)) throw new Error(`${what} is missing: run ${how}`);
  }
  const declines = !("network.downloads" in chosen) && Object.keys(files).some((path) => SERVED.test(path));
  const settings = { ...UNASKED, ...(declines ? { "network.downloads": "ask" } : {}), ...chosen };
  const folder = realpathSync(mkdtempSync(join(tmpdir(), "devforge-click-")));
  const project = existing ?? join(folder, "demo");
  for (const [path, text] of Object.entries(files)) {
    mkdirSync(dirname(join(project, path)), { recursive: true });
    writeFileSync(join(project, path), text);
  }
  if (git) {
    const who = ["-c", "user.name=Click Test", "-c", "user.email=click@example.com", "-c", "commit.gpgsign=false"];
    for (const args of [["init", "-q", "-b", "main"], ["add", "."], [...who, "commit", "-q", "-m", "Start"]]) {
      execFileSync("git", args, { cwd: project });
    }
  }
  let plugins = PLUGINS;
  if (without.length > 0) {
    const some = join(folder, "plugins");
    mkdirSync(some);
    for (const from of PLUGINS) {
      for (const id of readdirSync(from)) {
        if (!without.some((name) => id.endsWith(`.${name}`))) {
          cpSync(join(from, id), join(some, id), { recursive: true, mode: constants.COPYFILE_FICLONE });
        }
      }
    }
    plugins = [some];
  }
  for (const [id, files] of Object.entries(own)) {
    for (const [path, text] of Object.entries(files)) {
      const file = join(folder, "home/plugins", id, path);
      mkdirSync(dirname(file), { recursive: true });
      // What a plugin runs is in `bin`.
      writeFileSync(file, text, { mode: path.startsWith("bin/") ? 0o755 : 0o644 });
    }
  }
  if (RESOURCES) cpSync(RESOURCES, join(folder, "home/resources"), { recursive: true, mode: constants.COPYFILE_FICLONE });
  if (remote) {
    // One folder of resources, as the package for other computers has it.
    const resources = join(folder, "far");
    for (const from of plugins) {
      cpSync(from, join(resources, "plugins"), { recursive: true, mode: constants.COPYFILE_FICLONE });
    }
    plugins = [resources];
    mkdirSync(join(folder, "home/devforge"), { recursive: true });
    writeFileSync(join(folder, "home/devforge/settings.json"), JSON.stringify({ "appearance.language": "en", ...settings }));
  }
  // Node.js alone: its folder usually holds more.
  const few = join(folder, "programs");
  if (bare) {
    mkdirSync(few);
    symlinkSync(process.execPath, join(few, process.platform === "win32" ? "node.exe" : "node"));
  }
  const system = process.platform === "win32" ? `${process.env.SystemRoot ?? ""}\\System32` : "/usr/bin:/bin:/usr/sbin:/sbin";
  const PATH = [programs, bare ? few : undefined, bare ? system : (process.env.PATH ?? "")].filter((one) => one !== undefined).join(delimiter);
  const host = spawn(HOST, [PAGE, join(folder, "home"), project, ...plugins], {
    stdio: ["pipe", "pipe", "inherit"],
    env: {
      ...process.env,
      // Else a program run by the IDE takes itself for one of these tests.
      NODE_TEST_CONTEXT: undefined,
      HOMEBREW_PREFIX: homebrew ?? join(folder, "no-homebrew"),
      CLICK_SETTINGS: JSON.stringify(settings),
      CLICK_SERVER: remote ? SERVER : undefined,
      CLICK_MARKET: market ? JSON.stringify(market) : undefined,
      CLICK_WELCOME: welcome ? "1" : undefined,
      ...(programs || bare ? { PATH } : {}),
    },
  });
  const ended = new Promise((done) => host.once("exit", done).once("error", done));
  let browser: Browser | undefined;
  const stop = async () => {
    await browser?.close();
    // It ends with its input, once the programs it runs are stopped.
    host.stdin?.end();
    const late = setTimeout(() => host.kill("SIGKILL"), 15_000);
    await ended;
    clearTimeout(late);
    await removed(folder);
  };
  try {
    const url = await address(host);
    browser = await chromium.launch(CHANNEL ? { channel: CHANNEL } : {});
    const page = await browser.newPage({ viewport: { width: 1400, height: 900 }, locale: "en-US" });
    page.setDefaultTimeout(15_000);
    const errors: string[] = [];
    const allowed: RegExp[] = [];
    page.on("pageerror", (error) => errors.push(String(error)));
    page.on("console", (message) => {
      if (message.type() === "error" && !allowed.some((error) => error.test(message.text()))) errors.push(message.text());
    });
    const ready = () => (welcome ? page.getByRole("dialog") : page.getByRole("menubar")).waitFor();
    if (before) await page.addInitScript(before);
    if (declines) {
      const question = page.getByRole("dialog", { name: "Download a component?" });
      await page.addLocatorHandler(question, async () => {
        const server = SERVERS.test((await question.textContent()) ?? "");
        await question.getByRole("button", { name: server ? "Not Now" : "Download", exact: true }).click();
      });
    }
    await page.goto(url);
    await ready();
    return {
      page,
      project,
      host,
      reload: async () => {
        await page.reload();
        await ready();
      },
      allow: (error) => void allowed.push(error),
      close: async () => {
        // To see where a test ended: a folder for a picture of each.
        const shots = process.env.CLICK_SHOTS;
        if (shots) await page.screenshot({ path: join(shots, `${basename(process.argv[1] ?? "test")}-${Date.now()}.png`) }).catch(() => {});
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
    [...document.querySelectorAll(".cm-line, .cm-df-breakpoint, .cm-df-bookmark, .cm-df-annotation")].map((e) => e.textContent).concat(String(getSelection())),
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

/** Clicks the button of the tool window `name`, or its entry among those without a button. */
export async function toolWindow(page: Page, name: string): Promise<void> {
  const stripe = page.getByRole("navigation", { name: "Left tool windows" });
  await stripe.getByRole("button", { name: "Project", exact: true }).waitFor();
  const button = stripe.getByRole("button", { name, exact: true });
  const more = stripe.getByRole("button", { name: "More tool windows", exact: true });
  // Windows of plugins may come after the project's.
  await button.or(more).first().waitFor();
  // A window that opens meanwhile takes a place, and may send the button to the others.
  for (let left = 3; left > 0 && (await button.isVisible()); left -= 1) {
    const clicked = await button.click({ timeout: 5_000 }).then(
      () => true,
      () => false,
    );
    if (clicked) return;
  }
  await more.click();
  await page.getByRole("menuitem", { name, exact: true }).click();
}

/** Opens a file at the top of the project from the project view, with the cursor on `line`. */
export async function openFile(page: Page, name: string, line = 1): Promise<void> {
  const project = page.getByRole("navigation", { name: "Left tool windows" }).getByRole("button", { name: "Project", exact: true });
  await project.waitFor();
  // Another tool window may have its place.
  if (!(await page.getByRole("region", { name: "Project", exact: true }).isVisible())) await project.click();
  await page.getByRole("treeitem", { name }).dblclick();
  // Until then the lines on screen are those of another file.
  await page.getByRole("tab", { name, selected: true }).first().waitFor();
  await page.locator(".cm-line:visible").nth(line - 1).click();
}

/** Sets a breakpoint on the line on screen that holds `text`, by a click beside it. */
export async function stopAt(page: Page, text: string): Promise<void> {
  const line = page.locator(".cm-line:visible", { hasText: text }).first();
  const mark = page.locator(".cm-df-breakpoint:visible").first();
  // A notice that comes above the text between looking and clicking moves the lines.
  for (let left = 5; left > 0; left -= 1) {
    const [at, gutter] = [await line.boundingBox(), await page.locator(".cm-df-breakpoints:visible").boundingBox()];
    if (!at || !gutter) throw new Error("the line has no place");
    await page.mouse.click(gutter.x + gutter.width / 2, at.y + at.height / 2);
    await mark.waitFor({ timeout: 3_000 }).catch(() => {});
    const beside = () =>
      page.evaluate((text) => {
        const middle = (element: Element) => (element.getBoundingClientRect().top + element.getBoundingClientRect().bottom) / 2;
        const shown = (kind: string) => [...document.querySelectorAll(kind)].filter((element) => element.getClientRects().length > 0);
        const line = shown(".cm-line").find((element) => element.textContent?.includes(text));
        return line !== undefined && shown(".cm-df-breakpoint").some((element) => Math.abs(middle(element) - middle(line)) < 6);
      }, text);
    if (await beside()) return;
    if (await mark.isVisible()) {
      await mark.click();
      await mark.waitFor({ state: "detached" });
    }
  }
  throw new Error(`no breakpoint beside ${text}`);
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
  await page.getByRole("menu").first().waitFor();
  await choosePath(page, item);
}

/** The items of the open menu, a submenu's as `Submenu > Item`, and which of them are off. */
async function itemsOf(page: Page, level = 0, under = ""): Promise<{ label: string; off: boolean }[]> {
  const menu = page.getByRole("menu").nth(level);
  const found: { label: string; off: boolean }[] = [];
  for (const item of await menu.locator(":scope > [role=menuitem]").all()) {
    // A mark or a picture may stand before the name.
    const label = (await item.locator("> span.flex-1").textContent()) ?? "";
    if ((await item.getAttribute("aria-haspopup")) === null) {
      found.push({ label: under + label, off: (await item.getAttribute("aria-disabled")) === "true" });
      continue;
    }
    await item.hover();
    await page.getByRole("menu").nth(level + 1).waitFor();
    found.push(...(await itemsOf(page, level + 1, `${under}${label} > `)));
  }
  return found;
}

/** Chooses `path` (`Submenu > Item`) in the open menu. */
async function choosePath(page: Page, path: string): Promise<void> {
  const labels = path.split(" > ");
  for (const [level, label] of labels.entries()) {
    const item = page.getByRole("menu").nth(level).locator(":scope > [role=menuitem]").filter({ has: page.getByText(label, { exact: true }) });
    if (level < labels.length - 1) {
      await item.hover();
      await page.getByRole("menu").nth(level + 1).waitFor();
    } else await item.click();
  }
}

/**
 * The items of a menu that are off or did nothing a user can see, but for those `quiet` gives a
 * reason for.
 * `prepare` brings the page to where the menu is opened, and `show` opens it.
 */
export async function silentItems(app: App, quiet: Record<string, string>, prepare: () => Promise<void>, show: () => Promise<void>): Promise<string[]> {
  const { page } = app;
  await prepare();
  await settled(page);
  await show();
  await page.getByRole("menu").first().waitFor();
  const items = await itemsOf(page);
  const silent: string[] = [];
  for (const { label: item, off } of items) {
    if (item in quiet) continue;
    if (off) {
      silent.push(`${item} (off)`);
      continue;
    }
    await app.reload();
    await prepare();
    const before = await settled(page);
    await show();
    await page.getByRole("menu").first().waitFor();
    await choosePath(page, item);
    if (!(await changes(page, before))) silent.push(item);
  }
  return silent;
}
