// The Git windows on a real repository: finding commits, undoing one, moving the branch, putting
// changes aside and bringing them back, and pushing from the menu.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { existsSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";
import { crc32, deflateSync } from "node:zlib";

import type { Page } from "playwright-core";

import { type App, choose, open, openFile, toolWindow } from "./app.ts";

/** Opens a project with the commits Start, "Teach it to count" (by Bo) and "Say goodbye". */
async function repository(): Promise<{ app: App; git: (...args: string[]) => string }> {
  const app = await open({ "a.txt": "one\n", "b.txt": "hello\n" }, { git: true });
  const git = (...args: string[]) => execFileSync("git", args, { cwd: app.project, encoding: "utf8" }).trim();
  git("config", "user.name", "Click Test");
  git("config", "user.email", "click@example.com");
  git("config", "commit.gpgsign", "false");
  git("config", "core.autocrlf", "false");
  writeFileSync(join(app.project, "a.txt"), "one\ntwo\n");
  git("commit", "-q", "-am", "Teach it to count", "--author", "Bo <bo@example.com>");
  writeFileSync(join(app.project, "b.txt"), "goodbye\n");
  git("commit", "-q", "-am", "Say goodbye");
  await app.reload();
  return { app, git };
}

/** Waits until `done`, which looks at files or runs git. */
async function until(done: () => boolean): Promise<void> {
  for (let left = 100; !done(); left -= 1) {
    assert.ok(left > 0, `still not: ${done}`);
    await new Promise((next) => setTimeout(next, 100));
  }
}

const log = (page: Page) => page.getByRole("region", { name: "Git Log", exact: true });
const row = (page: Page, text: string) => log(page).getByRole("option").filter({ hasText: text });

async function fromMenu(page: Page, commit: string, item: string): Promise<void> {
  await row(page, commit).first().click({ button: "right" });
  await page.getByRole("menu").getByRole("menuitem").filter({ has: page.getByText(item, { exact: true }) }).click();
}

test("a commit is found, undone, and the branch moved", async () => {
  const { app, git } = await repository();
  const { page, project } = app;
  try {
    await toolWindow(page, "Git Log");
    await row(page, "Say goodbye").waitFor();
    const words = log(page).getByRole("searchbox", { name: "Message or hash" });
    await words.fill("COUNT");
    await row(page, "Say goodbye").waitFor({ state: "detached" });
    assert.equal(await row(page, "Teach it to count").count(), 1);
    await words.fill(git("rev-parse", "HEAD").slice(0, 9));
    await row(page, "Say goodbye").waitFor();
    await words.fill("");
    await log(page).getByRole("searchbox", { name: "Author" }).fill("bo@");
    await row(page, "Start").waitFor({ state: "detached" });
    await row(page, "Teach it to count").waitFor();
    await log(page).getByRole("searchbox", { name: "Author" }).fill("");
    await row(page, "Start").waitFor();

    await fromMenu(page, "Say goodbye", "Revert Commit");
    await row(page, 'Revert "Say goodbye"').waitFor();
    assert.equal(readFileSync(join(project, "b.txt"), "utf8"), "hello\n");

    await fromMenu(page, "Teach it to count", "New Branch from Here…");
    await page.getByRole("dialog").getByRole("textbox", { name: "Branch name" }).fill("counting");
    await page.getByRole("dialog").getByRole("button", { name: "Create" }).click();
    await page.getByRole("dialog").waitFor({ state: "detached" });
    assert.equal(git("log", "-1", "--format=%s %D"), "Teach it to count HEAD -> counting");

    await fromMenu(page, "Start", "Reset counting to Here…");
    await page.getByRole("dialog").getByText("1 commit leaves the branch.").waitFor();
    await page.getByRole("dialog").getByRole("button", { name: "Reset", exact: true }).click();
    await page.getByRole("dialog").waitFor({ state: "detached" });
    assert.equal(git("log", "-1", "--format=%s"), "Start");
    assert.equal(git("diff", "--name-only"), "a.txt");
  } finally {
    await app.close();
  }
});

test("changes are put aside and come back", async () => {
  const { app, git } = await repository();
  const { page, project } = app;
  try {
    writeFileSync(join(project, "a.txt"), "half done\n");
    writeFileSync(join(project, "new.txt"), "new\n");
    await choose(page, "VCS", "Stash Changes…");
    const dialog = page.getByRole("dialog");
    await dialog.getByRole("button", { name: "Cancel" }).click();
    const commit = page.getByRole("region", { name: "Commit", exact: true });
    await commit.getByRole("treeitem").filter({ hasText: "Unversioned Files" }).getByRole("checkbox").click();
    await commit.getByRole("button", { name: "Stash…" }).click();
    await dialog.getByRole("textbox", { name: "Description (optional)" }).fill("Later");
    await dialog.getByRole("button", { name: "Stash", exact: true }).click();
    await commit.getByText("No changes", { exact: true }).waitFor();
    assert.equal(git("status", "--short"), "");
    assert.equal(existsSync(join(project, "new.txt")), false);

    await choose(page, "VCS", "Show Stashed Changes");
    await row(page, "Later").click();
    await log(page).getByRole("option").filter({ hasText: "new.txt" }).dblclick();
    await dialog.locator(".cm-line", { hasText: "new" }).waitFor();
    await dialog.getByRole("button", { name: "Close" }).click();
    await dialog.waitFor({ state: "detached" });
    await fromMenu(page, "Later", "Apply and Delete");
    await log(page).getByText("No stashed changes").waitFor();
    assert.equal(readFileSync(join(project, "a.txt"), "utf8"), "half done\n");
    assert.equal(readFileSync(join(project, "new.txt"), "utf8"), "new\n");
  } finally {
    await app.close();
  }
});

test("Push from the menu pushes though the Commit window was closed", async () => {
  const { app, git } = await repository();
  const { page, project } = app;
  try {
    const remote = join(project, "..", "remote.git");
    git("init", "-q", "--bare", remote);
    git("remote", "add", "origin", remote);
    const dialog = page.getByRole("dialog");
    await choose(page, "VCS", "Push");
    await dialog.getByText("main → origin/main").waitFor();
    assert.equal(await dialog.getByRole("listitem").count(), 3);
    await dialog.getByRole("button", { name: "Push", exact: true }).click();
    await page.getByText("Pushed to origin/main").waitFor();
    const pushed = () => git("--git-dir", remote, "rev-parse", "main");
    assert.equal(pushed(), git("rev-parse", "HEAD"));

    // Another commit in place of the pushed one: only a forced push gets past it.
    git("commit", "-q", "--amend", "-m", "Say it better");
    await page.getByRole("region", { name: "Commit", exact: true }).getByText("main ↑1 ↓1").waitFor();
    await choose(page, "VCS", "Push");
    await dialog.getByText("Say it better").waitFor();
    assert.equal(await dialog.getByRole("button", { name: "Push", exact: true }).isDisabled(), true);
    await dialog.getByRole("checkbox").click();
    await dialog.getByRole("button", { name: "Force Push" }).click();
    await dialog.waitFor({ state: "detached" });
    assert.equal(pushed(), git("rev-parse", "HEAD"));
  } finally {
    await app.close();
  }
});

test("what was typed and not saved is committed, and goes when rolled back", async () => {
  const { app, git } = await repository();
  const { page, project } = app;
  try {
    await openFile(page, "a.txt");
    await page.keyboard.press("Home");
    await page.keyboard.type("saved ");
    await page.keyboard.press("ControlOrMeta+s");
    await toolWindow(page, "Commit");
    const commit = page.getByRole("region", { name: "Commit", exact: true });
    await commit.getByRole("treeitem").filter({ hasText: "a.txt" }).waitFor();
    await page.locator(".cm-line:visible").first().click();
    await page.keyboard.press("Home");
    await page.keyboard.type("typed ");
    await commit.getByRole("textbox", { name: "Commit message" }).fill("With what was typed");
    await commit.getByRole("button", { name: "Commit", exact: true }).click();
    await commit.getByText("No changes", { exact: true }).waitFor();
    assert.equal(git("show", "HEAD:a.txt"), "typed saved one\ntwo");

    writeFileSync(join(project, "a.txt"), "outside\n");
    await page.locator(".cm-line:visible", { hasText: "outside" }).waitFor();
    await commit.getByRole("treeitem").filter({ hasText: "a.txt" }).waitFor();
    await page.locator(".cm-line:visible").first().click();
    await page.keyboard.type("more ");
    await commit.getByRole("button", { name: "Rollback" }).click();
    await page.getByRole("dialog").getByRole("button", { name: "Roll Back" }).click();
    await page.locator(".cm-line:visible", { hasText: "typed saved one" }).waitFor();
    assert.equal(git("status", "--short"), "");
  } finally {
    await app.close();
  }
});

test("a commit is tagged, and commits are joined and renamed", async () => {
  const { app, git } = await repository();
  const { page } = app;
  const dialog = page.getByRole("dialog");
  try {
    await toolWindow(page, "Git Log");
    await row(page, "Say goodbye").waitFor();
    await fromMenu(page, "Teach it to count", "New Tag…");
    await dialog.getByRole("textbox", { name: "Tag name" }).fill("v1");
    await dialog.getByRole("button", { name: "Create" }).click();
    await dialog.waitFor({ state: "detached" });
    assert.equal(git("rev-parse", "v1"), git("rev-parse", "HEAD~1"));
    await row(page, "Teach it to count").getByText("v1", { exact: true }).waitFor();
    await fromMenu(page, "Teach it to count", "Delete Tag v1…");
    await dialog.getByRole("button", { name: "Delete" }).click();
    await dialog.waitFor({ state: "detached" });
    assert.equal(git("tag"), "");

    await fromMenu(page, "Teach it to count", "Edit Commits from Here…");
    const rewrite = dialog.getByRole("button", { name: "Rewrite Branch" });
    assert.ok(await rewrite.isDisabled(), "nothing to do yet");
    const act = async (commit: string, action: string) => {
      await dialog.getByRole("combobox", { name: `What to do with ${commit}` }).click();
      await page.getByRole("option", { name: action, exact: true }).click();
    };
    await act("Teach it to count", "Change message");
    await dialog.getByRole("textbox", { name: "Commit message" }).fill("Count and leave");
    await act("Say goodbye", "Join, drop message");
    await rewrite.click();
    await dialog.waitFor({ state: "detached" });
    await row(page, "Count and leave").waitFor();
    assert.equal(git("log", "--format=%s"), "Count and leave\nStart");
    assert.equal(git("show", "HEAD:b.txt"), "goodbye");
  } finally {
    await app.close();
  }
});

test("a conflict is resolved in the editor and marked resolved", async () => {
  const { app, git } = await repository();
  const { page, project } = app;
  try {
    git("switch", "-q", "-c", "topic", "HEAD~1");
    writeFileSync(join(project, "b.txt"), "good morning\n");
    git("commit", "-q", "-am", "Say good morning");
    git("switch", "-q", "main");
    assert.throws(() => execFileSync("git", ["merge", "topic"], { cwd: project, stdio: "ignore" }));
    await app.reload();
    await openFile(page, "b.txt");
    const conflict = page.getByRole("group", { name: "Merge conflict" });
    await conflict.waitFor();

    const commit = page.getByRole("region", { name: "Commit", exact: true });
    if (!(await commit.isVisible())) await toolWindow(page, "Commit");
    await commit.getByRole("treeitem").filter({ hasText: "b.txt" }).click();
    await commit.getByRole("button", { name: "Mark as Resolved" }).click();
    await commit.getByText("b.txt still has conflicts in it").waitFor();

    await conflict.getByRole("button", { name: "Keep Both" }).click();
    await conflict.waitFor({ state: "detached" });
    await page.keyboard.press("ControlOrMeta+s");
    await until(() => readFileSync(join(project, "b.txt"), "utf8") === "goodbye\ngood morning\n");
    await commit.getByRole("treeitem").filter({ hasText: "b.txt" }).click();
    await commit.getByRole("button", { name: "Mark as Resolved" }).click();
    await commit.getByText("still has conflicts").waitFor({ state: "detached" });
    await until(() => git("diff", "--name-only", "--diff-filter=U") === "");
  } finally {
    await app.close();
  }
});

test("the commit that broke something is found, by hand and by a command", async () => {
  const { app, git } = await repository();
  const { page, project } = app;
  try {
    for (const n of [1, 2, 3, 4, 5]) {
      writeFileSync(join(project, "n.txt"), n < 4 ? `fine ${n}` : `wrong ${n}`);
      git("add", "-A");
      git("commit", "-q", "-m", `Change ${n}`);
    }
    const four = git("rev-parse", "HEAD~1").slice(0, 8);
    await app.reload();
    await toolWindow(page, "Git Log");
    await row(page, "Change 5").waitFor();
    const bar = log(page).getByRole("group", { name: "Finding the commit that broke it" });
    const dialog = page.getByRole("dialog");
    const found = bar.getByText(`${four} by Click Test broke it`);
    const end = async () => {
      await bar.getByRole("button", { name: "End Search" }).click();
      await bar.waitFor({ state: "detached" });
      assert.equal(git("symbolic-ref", "--short", "HEAD"), "main");
    };

    await fromMenu(page, "Change 5", "Find What Broke Since Here…");
    await dialog.getByRole("button", { name: "Start" }).click();
    await dialog.getByText("The broken commit must come after the one that works").waitFor();
    await dialog.getByRole("button", { name: "Cancel" }).click();

    await fromMenu(page, "Teach it to count", "Find What Broke Since Here…");
    await dialog.getByRole("button", { name: "Start" }).click();
    await bar.waitFor();
    for (let left = 5; !(await found.isVisible()); left -= 1) {
      assert.ok(left > 0, "not found");
      const head = git("rev-parse", "HEAD");
      const works = !readFileSync(join(project, "n.txt"), "utf8").startsWith("wrong");
      await bar.getByText(head.slice(0, 8)).waitFor();
      await bar.getByRole("button", { name: works ? "Works" : "Broken" }).click();
      await found.or(bar.getByText("Does").filter({ hasNotText: head.slice(0, 8) })).first().waitFor();
    }
    await row(page, "Change 4").getByText("broke it").waitFor();
    await end();

    await fromMenu(page, "Teach it to count", "Find What Broke Since Here…");
    await dialog.getByRole("textbox", { name: "Test command" }).fill("git grep -q fine -- n.txt");
    await dialog.getByRole("button", { name: "Start" }).click();
    await found.waitFor();
    await end();
  } finally {
    await app.close();
  }
});

test("a working tree is made, refused, and removed", async () => {
  const { app, git } = await repository();
  const { page, project } = app;
  const made = `${project}-side-job`;
  try {
    await page.getByRole("button", { name: git("branch", "--show-current"), exact: true }).click();
    await page.getByRole("button", { name: "Working Trees…" }).click();
    const dialog = page.getByRole("dialog", { name: /^Working trees of/ });
    const trees = dialog.getByRole("list", { name: "Working trees" }).getByRole("listitem");
    await trees.filter({ hasText: "This window" }).waitFor();
    await dialog.getByRole("textbox", { name: "Branch name" }).fill("side/job");
    assert.ok((await dialog.getByRole("textbox", { name: "Folder" }).inputValue()).endsWith("-side-job"));
    await dialog.getByRole("checkbox", { name: "Open it in a window" }).click();
    await dialog.getByRole("button", { name: "Create" }).click();
    await trees.filter({ hasText: "side/job" }).waitFor();
    assert.equal(readFileSync(join(made, "b.txt"), "utf8"), "goodbye\n");
    // The branch is there now, so another cannot be made with its name.
    await dialog.getByRole("textbox", { name: "Branch name" }).fill("side/job");
    await dialog.getByRole("button", { name: "Create" }).click();
    await page.getByText("already exists and is not empty").first().waitFor();

    // Changes are only thrown away when the user says so again.
    writeFileSync(join(made, "b.txt"), "changed\n");
    await trees.filter({ hasText: "side/job" }).getByRole("button", { name: /^Remove/ }).click();
    const sure = page.getByRole("dialog", { name: "Remove the working tree?" });
    await sure.getByRole("button", { name: "Remove", exact: true }).click();
    await sure.getByText("has changes that are not committed").waitFor();
    assert.ok(existsSync(made));
    await sure.getByRole("button", { name: "Remove", exact: true }).click();
    await sure.waitFor({ state: "detached" });
    await trees.filter({ hasText: "side/job" }).waitFor({ state: "detached" });
    assert.ok(!existsSync(made));
    assert.equal(git("branch", "--list", "side/job"), "side/job");
  } finally {
    rmSync(made, { recursive: true, force: true });
    await app.close();
  }
});

test("the line the cursor is on says who last changed it", async () => {
  const { app, git } = await repository();
  const { page } = app;
  try {
    await openFile(page, "a.txt", 3);
    const editor = page.locator(".cm-content").first();
    const note = editor.locator(".cm-df-line-note");
    await editor.locator(".cm-line").nth(1).click();
    await note.filter({ hasText: /^Bo, \d{4}-\d\d-\d\d · Teach it to count$/ }).waitFor();
    if (process.env.SHOTS) await page.screenshot({ path: `${process.env.SHOTS}/blame.png` });
    await page.keyboard.type("x");
    await note.waitFor({ state: "detached" });
    await page.keyboard.press("ControlOrMeta+s");
    await until(() => readFileSync(join(app.project, "a.txt"), "utf8").includes("x"));
    git("commit", "-q", "-am", "Change two");
    await page.evaluate(() => window.dispatchEvent(new Event("focus")));
    await note.filter({ hasText: "Click Test, " }).filter({ hasText: "Change two" }).waitFor();
  } finally {
    await app.close();
  }
});

test("a commit with a password or an unwanted message is asked about first", async () => {
  const app = await open({ "a.txt": "one\n" }, { git: true, settings: { "git.messageRule": "conventional" } });
  const { page } = app;
  const git = (...args: string[]) => execFileSync("git", args, { cwd: app.project, encoding: "utf8" }).trim();
  git("config", "user.name", "Click Test");
  git("config", "user.email", "click@example.com");
  git("config", "commit.gpgsign", "false");
  writeFileSync(join(app.project, "a.txt"), 'one\ntoken = "a1B2c3D4e5F6g7H8i9J0"\n');
  try {
    await app.reload();
    await toolWindow(page, "Commit");
    const commits = page.getByRole("region", { name: "Commit", exact: true });
    await commits.getByRole("textbox", { name: "Commit message" }).fill("Add it");
    await commits.getByRole("button", { name: "Commit", exact: true }).click();
    const asked = page.getByRole("dialog", { name: "Look at this before committing" });
    await asked.getByText("The first line does not begin with a type").waitFor();
    if (process.env.SHOTS) await page.screenshot({ path: `${process.env.SHOTS}/review.png` });
    await asked.getByRole("button", { name: /a\.txt:2/ }).click();
    await page.getByRole("tab", { name: "a.txt" }).waitFor();
    assert.equal(git("log", "-1", "--format=%s"), "Start");
    await commits.getByRole("button", { name: "Commit", exact: true }).click();
    await asked.getByRole("button", { name: "Commit Anyway" }).click();
    await until(() => git("log", "-1", "--format=%s") === "Add it");
    await asked.waitFor({ state: "detached" });
  } finally {
    await app.close();
  }
});

test("changes are copied as a patch, and it is applied after a look at it", async () => {
  const { app, git } = await repository();
  const { page, project } = app;
  try {
    // The clipboard of the test: a page may not read the real one.
    await page.evaluate(() => {
      let held = "";
      Object.assign(navigator.clipboard, {
        writeText: async (text: string) => void (held = text),
        readText: async () => held,
      });
    });
    const commit = page.getByRole("region", { name: "Commit", exact: true });
    const patches = commit.getByRole("button", { name: "Patch", exact: true });
    const item = (name: string) => page.getByRole("menu").getByRole("menuitem", { name });
    writeFileSync(join(project, "a.txt"), "one\ntwo\nthree\n");
    writeFileSync(join(project, "b.txt"), "farewell\n");
    await toolWindow(page, "Commit");
    await commit.getByRole("treeitem").filter({ hasText: "b.txt" }).waitFor();
    await patches.click();
    await item("Copy Chosen Files as Patch").click();
    await page.getByText("Patch copied").waitFor();
    git("checkout", "--", ".");
    writeFileSync(join(project, "b.txt"), "so long\n");

    await patches.click();
    await item("Apply from Clipboard…").click();
    const dialog = page.getByRole("dialog", { name: "Apply patch" });
    const files = dialog.getByRole("listitem");
    await files.filter({ hasText: "a.txt" }).filter({ hasText: "+1" }).waitFor();
    await files.filter({ hasText: "b.txt" }).filter({ hasText: "Does not fit" }).waitFor();
    await dialog.getByLabel("Changes to the file").getByText("+three").waitFor();
    await files.filter({ hasText: "b.txt" }).getByRole("button").click();
    await dialog.getByText("The file is not as the patch expects").waitFor();
    if (process.env.SHOTS) await page.screenshot({ path: join(process.env.SHOTS, "patch.png") });
    const apply = dialog.getByRole("button", { name: "Apply" });
    assert.equal(await apply.isDisabled(), true);
    await files.filter({ hasText: "b.txt" }).getByRole("checkbox").click();
    await apply.click();
    await dialog.waitFor({ state: "detached" });
    assert.equal(readFileSync(join(project, "a.txt"), "utf8"), "one\ntwo\nthree\n");
    assert.equal(readFileSync(join(project, "b.txt"), "utf8"), "so long\n");

    // What is no patch can be put right by hand.
    await page.evaluate(() => navigator.clipboard.writeText("hello"));
    await choose(page, "VCS", "Apply Patch from Clipboard…");
    const pasted = page.getByRole("dialog", { name: "Apply a pasted patch" });
    await pasted.getByText("This is not a patch").waitFor();
    await pasted.getByRole("button", { name: "Cancel" }).click();

    // A commit is copied with its message.
    await toolWindow(page, "Git Log");
    await fromMenu(page, "Say goodbye", "Copy as Patch");
    await page.waitForFunction(async () => /Subject: \[PATCH\] Say goodbye[^]*\+goodbye/.test(await navigator.clipboard.readText()));
  } finally {
    await app.close();
  }
});

/** A PNG file of `size` by `size` points in one color, with a white square of `hole` in it. */
function png(size: number, [r, g, b]: [number, number, number], hole: number): Buffer {
  const chunk = (type: string, data: Buffer) => {
    const body = Buffer.concat([Buffer.from(type), data]);
    const ends = Buffer.alloc(8);
    ends.writeUInt32BE(data.length, 0);
    ends.writeUInt32BE(crc32(body), 4);
    return Buffer.concat([ends.subarray(0, 4), body, ends.subarray(4)]);
  };
  const head = Buffer.alloc(13);
  head.writeUInt32BE(size, 0);
  head.writeUInt32BE(size, 4);
  head.set([8, 2], 8);
  const rows = Array.from({ length: size }, (_, y) => [0, ...Array.from({ length: size }, (_, x) => (x < hole && y < hole ? [255, 255, 255] : [r, g, b])).flat()]);
  return Buffer.concat([Buffer.from("89504e470d0a1a0a", "hex"), chunk("IHDR", head), chunk("IDAT", deflateSync(Buffer.from(rows.flat()))), chunk("IEND", Buffer.alloc(0))]);
}

test("a picture is compared with the one committed", async () => {
  const { app, git } = await repository();
  const { page, project } = app;
  try {
    writeFileSync(join(project, "icon.png"), png(32, [220, 40, 40], 8));
    git("add", "icon.png");
    git("commit", "-q", "-m", "Draw an icon");
    writeFileSync(join(project, "icon.png"), png(48, [40, 90, 220], 24));
    await app.reload();
    await toolWindow(page, "Commit");
    const commit = page.getByRole("region", { name: "Commit", exact: true });
    await commit.getByText("icon.png").dblclick();
    const dialog = page.getByRole("dialog");
    await dialog.getByText(/^32 × 32 · /).waitFor();
    await dialog.getByText(/^48 × 48 · /).waitFor();
    const shot = async (name: string) => {
      if (process.env.CLICK_SHOTS) await page.screenshot({ path: join(process.env.CLICK_SHOTS, `pictures-${name}.png`) });
    };
    assert.equal(await dialog.getByRole("img").count(), 2);
    await shot("beside");
    await dialog.getByRole("tab", { name: "Swipe" }).click();
    const part = dialog.getByRole("slider", { name: "How much of the new picture is shown" });
    const box = await part.boundingBox();
    if (!box) throw new Error("the slider has no place");
    await page.mouse.click(box.x + box.width / 4, box.y + box.height / 2);
    assert.equal(await part.getAttribute("aria-valuenow"), "25");
    await shot("swipe");
    await dialog.getByRole("tab", { name: "Overlay" }).click();
    await part.focus();
    await page.keyboard.press("ArrowRight");
    assert.equal(await part.getAttribute("aria-valuenow"), "30");
    await shot("overlay");
    await dialog.getByRole("tab", { name: "Difference" }).click();
    await part.waitFor({ state: "detached" });
    await shot("difference");
    await dialog.getByRole("button", { name: "Close" }).click();

    // The commit that added it has nothing to compare it with.
    await toolWindow(page, "Git Log");
    await row(page, "Draw an icon").first().click();
    await log(page).getByText("icon.png").dblclick();
    await dialog.getByText("No picture").waitFor();
    assert.ok(await dialog.getByRole("tab", { name: "Swipe" }).isDisabled());
  } finally {
    await app.close();
  }
});

test("a branch is compared with the one checked out, both ways", async () => {
  const { app, git } = await repository();
  const { page, project } = app;
  try {
    const main = git("branch", "--show-current");
    git("switch", "-q", "-c", "feature", "HEAD~1");
    writeFileSync(join(project, "c.txt"), "new\n");
    git("add", "-A");
    git("commit", "-q", "-m", "Add c");
    git("switch", "-q", main);
    await app.reload();

    await page.getByRole("button", { name: main }).click();
    await page.getByRole("button", { name: "Compare feature with the current branch" }).click();
    await log(page).getByText(`1 commit only in feature, 1 commit only in ${main}`).waitFor();
    await row(page, "Add c").waitFor();
    assert.equal(await row(page, "Teach it to count").count(), 0);
    await log(page).getByText("1 file changed").waitFor();
    await row(page, "c.txt").dblclick();
    const shown = page.getByRole("dialog");
    await shown.getByText(`Where feature left ${main}`).waitFor();
    await shown.getByRole("button", { name: "Close" }).click();
    await shown.waitFor({ state: "detached" });

    await row(page, "Add c").click();
    await log(page).getByText("Click Test <click@example.com>").waitFor();
    await log(page).getByRole("button", { name: "All Changes" }).click();
    await log(page).getByText(`Changed in feature since it left ${main}`).waitFor();

    await log(page).getByRole("button", { name: "Swap" }).click();
    await row(page, "Say goodbye").waitFor();
    await row(page, "b.txt").waitFor();
    assert.equal(await row(page, "Add c").count(), 0);
  } finally {
    await app.close();
  }
});
